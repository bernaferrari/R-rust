use super::*;

/// Connection state — the write-through design: write modes append bytes
/// to the real file on every write call so flush is observationally exact,
/// regular files fetch bounded windows at their logical cursor.
/// Mutation flows through RefCell interior mutability inside the shared
/// External Rc — every alias of the connection observes the same state.
pub struct ConnCell(pub std::cell::RefCell<ConnState>);

pub struct ConnState {
    pub(super) description: String,
    /// The backing path for file connections — raw connections carry no
    /// path at all, their bytes live in the in-memory buffer. Pipe
    /// connections carry the command text here.
    pub path: Option<String>,
    pub open: bool,
    pub readable: bool,
    pub read_buf: Vec<u8>,
    pub(super) input: FileInput,
    pub cursor: usize,
    pub(super) positions: FilePositions,
    pub(super) device: Option<std::io::BufWriter<std::fs::File>>,
    /// GNU's connection flavor — file/raw/pipe behavior differs even when
    /// the byte buffer shape is shared.
    pub kind: ConnKind,
    /// The mode requested at creation — closed file connections reopen
    /// through the temporary write-text mode exactly as GNU's cat and
    /// writeLines arrange.
    pub mode: String,
    /// Buffered payload for write pipes. rport materializes the pipe at
    /// close rather than streaming bytes into the child incrementally.
    pub pipe_buf: Vec<u8>,
    /// Exit status captured when a read pipe completes (or updated on close
    /// for write pipes), returned invisibly by `close(pipe_con)`.
    pub pipe_status: Option<i32>,
    /// Compressed-connection codec and level when this is a gzfile,
    /// bzfile, or xzfile write stream.
    pub compression: Option<(CompressionCodec, i32)>,
    /// Plain bytes accepted through a compressed write connection. They
    /// become exactly one compressed member when the connection closes.
    pub compression_buf: Vec<u8>,
    /// Stack of lines pushed back via `pushBack()` (top-of-stack = next line read).
    pub pushback: Vec<String>,
    pub(super) text_encoding: TextEncoding,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum TextEncoding {
    #[default]
    Native,
    Utf8Bom,
    Latin1,
    Utf16Le,
    Utf16Be,
    Utf16,
}

impl TextEncoding {
    pub(super) fn parse(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "" | "native.enc" | "utf-8" | "utf8" => Some(Self::Native),
            "utf-8-bom" => Some(Self::Utf8Bom),
            "latin1" | "iso-8859-1" => Some(Self::Latin1),
            "ucs-2le" | "ucs2le" | "utf-16le" | "utf16le" => Some(Self::Utf16Le),
            "ucs-2be" | "ucs2be" | "utf-16be" | "utf16be" => Some(Self::Utf16Be),
            "ucs-2" | "ucs2" | "utf-16" | "utf16" => Some(Self::Utf16),
            _ => None,
        }
    }

    pub(super) fn is_utf16(self) -> bool {
        matches!(self, Self::Utf16Le | Self::Utf16Be | Self::Utf16)
    }

    pub(super) fn decode_utf16(self, bytes: &[u8]) -> Vec<u8> {
        let (little_endian, payload) = match self {
            Self::Utf16Le => (true, bytes.strip_prefix(&[0xFF, 0xFE]).unwrap_or(bytes)),
            Self::Utf16Be => (false, bytes.strip_prefix(&[0xFE, 0xFF]).unwrap_or(bytes)),
            Self::Utf16 => {
                if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
                    (true, rest)
                } else if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
                    (false, rest)
                } else {
                    (cfg!(target_endian = "little"), bytes)
                }
            }
            _ => return bytes.to_vec(),
        };
        let units: Vec<u16> = payload
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| {
                if little_endian {
                    u16::from_le_bytes(c)
                } else {
                    u16::from_be_bytes(c)
                }
            })
            .collect();
        let text: String = char::decode_utf16(units)
            .map(|r| r.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect();
        text.into_bytes()
    }
}

#[derive(Default)]
pub(super) struct FilePositions {
    // Underlying file offset after filling GNU's text connection buffer.
    // The logical cursor still tracks only bytes the caller has consumed.
    pub(super) text_buffer_end: usize,
    // scan() reads one byte of the following field and pushes it back
    // without a line break. Binary reads bypass this byte.
    pub(super) scan_lookahead: Option<(usize, u8)>,
    pub(super) read: usize,
    pub(super) write: usize,
    pub(super) writing: bool,
}

impl ConnState {
    pub(in crate::primitives) fn writable(&self) -> bool {
        !self.readable || self.mode.contains('+')
    }

    pub(in crate::primitives) fn begin_read(&mut self) {
        if self.kind == ConnKind::File && self.positions.writing {
            self.positions.write = self.cursor;
            self.cursor = self.positions.read;
            self.positions.writing = false;
        }
    }

    pub(super) fn take_scan_prefix(&mut self) -> Option<char> {
        let (index, byte) = self.positions.scan_lookahead.take()?;
        if self.cursor == index + 1 {
            // Rejoin the byte with its source before decoding UTF-8.
            self.cursor = index;
            None
        } else {
            // An intervening binary read moved the underlying cursor.
            Some(char::from(byte))
        }
    }

    pub(super) fn discard_pushback(&mut self) {
        self.pushback.clear();
        self.positions.scan_lookahead = None;
    }

    pub(super) fn finish_text_read(&mut self, start: usize, end: usize) {
        // File connections fill 4096 bytes at a time, starting at the
        // current file offset after an explicit seek.
        const BUFFER_SIZE: usize = 4096;
        if self.kind == ConnKind::File && !self.binary() && self.compression.is_none() {
            let base = start.max(self.positions.text_buffer_end);
            if self.cursor > base {
                let fills = (self.cursor - base).div_ceil(BUFFER_SIZE);
                self.positions.text_buffer_end = base
                    .saturating_add(fills.saturating_mul(BUFFER_SIZE))
                    .min(end);
            }
        }
    }

    pub(super) fn binary(&self) -> bool {
        self.kind == ConnKind::Raw || self.mode.ends_with('b')
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ConnKind {
    Text,
    File,
    Raw,
    Pipe,
    Unz,
}

/// The compression codec a gzfile/bzfile/xzfile connection applies to
/// its write stream. The plain bytes buffer in the connection and the
/// container is materialized through the backing file when the stream
/// closes — the same complete-member bytes GNU's codec close emits.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CompressionCodec {
    Gzip,
    Bzip2,
    Xz,
}

/// Extract GNU's connection-table index from the integer vector object.
pub(super) fn connection_index(heap: &Heap, value: ValueId) -> Option<usize> {
    match heap.object(value) {
        Some(RObject::Integer(vals)) if vals.len() == 1 && vals[0] >= 0 => Some(vals[0] as usize),
        _ => None,
    }
}

/// Resolve the external identity object GNU's conn_id attribute exposes.
/// User connections resolve through the session's integer-indexed table;
/// pre-conversion external objects remain readable as a compatibility
/// fallback inside this implementation slice.
pub(super) fn connection_external(heap: &Heap, value: ValueId) -> Option<ValueId> {
    if matches!(heap.object(value), Some(RObject::External(_))) {
        return Some(value);
    }
    let index = connection_index(heap, value)?;
    if index < 3 {
        return None;
    }
    heap.io.connection_table.get(index).copied().flatten()
}

fn connection_payload(heap: &Heap, value: ValueId) -> Option<&std::rc::Rc<dyn std::any::Any>> {
    let external = connection_external(heap, value)?;
    let RObject::External(payload) = heap.object(external)? else {
        return None;
    };
    Some(
        payload
            .downcast_ref::<r_core::object::ConnectionIdentity>()
            .map_or(payload, |id| &id.cell),
    )
}

pub(in crate::primitives) fn connection_cell(
    heap: &Heap,
    value: ValueId,
) -> Option<std::rc::Rc<ConnCell>> {
    connection_payload(heap, value)?.clone().downcast().ok()
}

/// Borrow the shared state directly for operations that cannot mutate the heap.
pub fn with_conn<R>(heap: &Heap, value: ValueId, f: impl FnOnce(&mut ConnState) -> R) -> Option<R> {
    let cell = connection_payload(heap, value)?.downcast_ref::<ConnCell>()?;
    Some(f(&mut cell.0.borrow_mut()))
}

/// Register a user connection in GNU's lowest-free-slot table discipline —
/// stdin/stdout/stderr own indexes 0/1/2, so user connections start at 3.
fn register_connection(heap: &mut Heap, external: ValueId) -> i32 {
    for index in 3..heap.io.connection_table.len() {
        if heap.io.connection_table[index].is_none() {
            heap.io.connection_table[index] = Some(external);
            return index as i32;
        }
    }
    while heap.io.connection_table.len() < 3 {
        heap.io.connection_table.push(None);
    }
    heap.io.connection_table.push(Some(external));
    (heap.io.connection_table.len() - 1) as i32
}

/// Construct GNU's user-visible connection object: a length-one integer
/// vector carrying the table index, classed by flavor, with the shared
/// external identity in the conn_id attribute.
pub(super) fn make_connection_object(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    cell: std::rc::Rc<ConnCell>,
    flavor: &str,
) -> Result<ValueId, EvalError> {
    let serial = heap
        .io
        .connection_serial
        .checked_add(1)
        .ok_or(EvalError::TypeError("connection identity exhausted"))?;
    heap.io.connection_serial = serial;
    let external = heap.alloc(RObject::External(std::rc::Rc::new(
        r_core::object::ConnectionIdentity { serial, cell },
    )));
    let index = register_connection(heap, external);
    let conn = heap.alloc(RObject::Integer(vec![index]));
    let class = heap.alloc(RObject::String(vec![
        interner.intern_string(flavor),
        interner.intern_string("connection"),
    ]));
    let conn = copy_with_attrib(heap, interner, conn, "class", class)?;
    copy_with_attrib(heap, interner, conn, "conn_id", external)
}

/// GNU's standard connection objects — integer indexes 0, 1 and 2 with
/// only the terminal/connection class attribute.
pub(super) fn standard_connection_object(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    index: i32,
) -> Result<ValueId, EvalError> {
    let conn = heap.alloc(RObject::Integer(vec![index]));
    let class = heap.alloc(RObject::String(vec![
        interner.intern_string("terminal"),
        interner.intern_string("connection"),
    ]));
    copy_with_attrib(heap, interner, conn, "class", class)
}

pub fn is_connection(heap: &Heap, value: ValueId) -> bool {
    matches!(connection_index(heap, value), Some(0..=2))
        || connection_payload(heap, value).is_some_and(|payload| payload.is::<ConnCell>())
}
