//! Keep the native descriptor or virtual name, never a copy of a regular
//! file. Logical positions belong to the connection, so a failed admission
//! or a partially consumed decoding window never advances the next read.
use super::*;
use r_core::heap::WorkspaceCharge;
use std::io::{self, Read, Seek, SeekFrom};

enum Source {
    Host(std::fs::File),
    Virtual(String),
}

#[derive(Default)]
pub(super) struct FileInput {
    source: Option<Source>,
    // An inflated stream has a different coordinate system from its file.
    retained: Option<WorkspaceCharge>,
}

pub(in crate::primitives) struct Window {
    pub(in crate::primitives) bytes: Vec<u8>,
    charge: WorkspaceCharge,
}

pub(in crate::primitives) enum Request {
    Bytes(usize),
    Lines(usize),
    Strings(usize),
    All,
}

fn failed(_: io::Error) -> EvalError {
    EvalError::TypeError("error reading from connection")
}

impl Source {
    fn open(heap: &Heap, path: &str) -> io::Result<Self> {
        if r_core::vfile::browser_bytes(heap, path).is_some() {
            return Ok(Self::Virtual(path.to_owned()));
        }
        if heap.io.browser_files_enabled {
            return Err(io::ErrorKind::NotFound.into());
        }
        let host = r_core::path_policy::resolve_host_path(heap.io.path_policy.as_ref(), path)
            .ok_or(io::ErrorKind::PermissionDenied)?;
        // Reject nonseekable streams before open. On Unix a path changed
        // to a FIFO between the metadata check and open must never block.
        let supported = |m: std::fs::Metadata| m.is_file() || (cfg!(unix) && host == "/dev/null");
        if !supported(std::fs::metadata(&host)?) {
            return Err(io::ErrorKind::Unsupported.into());
        }
        let mut options = std::fs::OpenOptions::new();
        options.read(true);
        #[cfg(all(unix, not(target_arch = "wasm32")))]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.custom_flags(rustix::fs::OFlags::NONBLOCK.bits() as i32);
        }
        let file = options.open(&host)?;
        if !supported(file.metadata()?) {
            return Err(io::ErrorKind::Unsupported.into());
        }
        Ok(Self::Host(file))
    }

    fn len(&self, heap: &Heap) -> io::Result<usize> {
        match self {
            Self::Virtual(path) => Ok(Self::virtual_bytes(heap, path)?.len()),
            Self::Host(file) => usize::try_from(file.metadata()?.len()).map_err(io::Error::other),
        }
    }

    fn virtual_bytes<'a>(heap: &'a Heap, path: &str) -> io::Result<&'a [u8]> {
        r_core::vfile::browser_bytes(heap, path).ok_or_else(|| io::ErrorKind::NotFound.into())
    }

    fn read_at(&self, heap: &Heap, offset: usize, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Virtual(path) => Self::virtual_bytes(heap, path)?
                .get(offset..)
                .unwrap_or_default()
                .read(buf),
            Self::Host(file) => {
                let mut file = file;
                file.seek(SeekFrom::Start(offset as u64))?;
                file.read(buf)
            }
        }
    }

    fn window(&self, heap: &mut Heap, start: usize, request: Request) -> Result<Window, EvalError> {
        let mut bytes = Vec::new();
        let mut charge = heap.reserve_workspace(0)?;
        let mut chunk = [0; 4096];
        // Observe growth on each request, with a finite upper bound even
        // if another handle is continuously appending to the same file.
        let boundary = self.len(heap).map_err(failed)?;
        let mut previous_cr = false;
        let mut string_bytes = 0;
        let mut remaining = match request {
            Request::Bytes(n) | Request::Strings(n) | Request::Lines(n) => n,
            Request::All => usize::MAX,
        };
        while remaining > 0 || previous_cr {
            heap.check_numerical_limits()?;
            let offset = start
                .checked_add(bytes.len())
                .ok_or(EvalError::TypeError("invalid file offset"))?;
            let count = if matches!(request, Request::Bytes(_)) {
                remaining.min(chunk.len())
            } else {
                chunk.len()
            };
            let count = count.min(boundary.saturating_sub(offset));
            if count == 0 {
                break;
            }
            let count = match self.read_at(heap, offset, &mut chunk[..count]) {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                result => result.map_err(failed)?,
            };
            if count == 0 {
                break;
            }
            let mut used = count;
            match request {
                Request::Bytes(_) => remaining -= count,
                Request::All => {}
                Request::Lines(_) => {
                    for (i, &b) in chunk[..count].iter().enumerate() {
                        if previous_cr {
                            previous_cr = false;
                            if b == b'\n' {
                                continue;
                            }
                        }
                        if remaining == 0 {
                            used = i;
                            break;
                        }
                        if matches!(b, b'\n' | b'\r') {
                            remaining -= 1;
                            previous_cr = b == b'\r';
                        }
                    }
                }
                Request::Strings(_) => {
                    for (i, &b) in chunk[..count].iter().enumerate() {
                        string_bytes += 1;
                        if b == 0 || string_bytes == 10_000 {
                            string_bytes = 0;
                            remaining -= 1;
                            if remaining == 0 {
                                used = i + 1;
                                break;
                            }
                        }
                    }
                }
            }
            let end = bytes
                .len()
                .checked_add(used)
                .ok_or(EvalError::TypeError("allocation is too large"))?;
            if end > bytes.capacity() {
                // Both allocations can coexist during growth. Drop the
                // original charge only after the resize has succeeded.
                let capacity = bytes.capacity().saturating_mul(2).max(end);
                let (target, new) = match heap.reserve_workspace(capacity) {
                    Ok(new) => (capacity, new),
                    Err(_) => (end, heap.reserve_workspace(end)?),
                };
                bytes
                    .try_reserve_exact(target - bytes.len())
                    .map_err(|_| EvalError::TypeError("allocation is too large"))?;
                charge = new;
            }
            bytes.extend_from_slice(&chunk[..used]);
        }
        Ok(Window { bytes, charge })
    }
}

impl FileInput {
    pub(super) fn open(
        heap: &mut Heap,
        path: &str,
        mode: &str,
        compressed: bool,
    ) -> Result<(Self, Vec<u8>), EvalError> {
        let source = Source::open(heap, path)
            .map_err(|_| EvalError::Condition("cannot open the connection".to_owned()))?;
        Self::from_source(heap, source, mode, compressed)
    }

    pub(super) fn open_reporting(
        heap: &mut Heap,
        interner: &mut SymbolInterner,
        caller: ValueId,
        path: &str,
        description: &str,
        mode: &str,
        flavor: &str,
    ) -> Result<(Self, Vec<u8>), RSignal> {
        let source = Source::open(heap, path)
            .map_err(|error| open_error(heap, interner, caller, description, flavor, error))?;
        Self::from_source(
            heap,
            source,
            mode,
            matches!(flavor, "gzfile" | "bzfile" | "xzfile"),
        )
        .map_err(RSignal::from)
    }

    fn from_source(
        heap: &mut Heap,
        source: Source,
        mode: &str,
        compressed: bool,
    ) -> Result<(Self, Vec<u8>), EvalError> {
        if !mode.contains('+') && (compressed || !mode.ends_with('b')) {
            let header = source.window(heap, 0, Request::Bytes(10))?;
            if super::super::serialization::compressed_header(&header.bytes) {
                drop(header);
                let encoded = source.window(heap, 0, Request::All)?;
                let bytes = super::super::serialization::decode_container(heap, encoded.bytes)?;
                drop(encoded.charge);
                return Ok((Self::retained(heap, bytes.capacity())?, bytes));
            }
        }
        Ok((
            Self {
                source: Some(source),
                retained: None,
            },
            Vec::new(),
        ))
    }

    pub(super) fn retained(heap: &mut Heap, capacity: usize) -> Result<Self, EvalError> {
        Ok(Self {
            source: None,
            retained: Some(heap.reserve_workspace(capacity)?),
        })
    }

    /// R leaves the first read at fopen's position on update streams.
    /// Darwin opens a+ at EOF. Virtual files retain their portable origin.
    pub(super) fn initial_read_position(&self, append_offset: usize) -> usize {
        if cfg!(target_vendor = "apple") && matches!(self.source, Some(Source::Host(_))) {
            append_offset
        } else {
            0
        }
    }

    pub(super) fn live(&self) -> bool {
        self.source.is_some()
    }

    pub(super) fn window(
        &self,
        heap: &mut Heap,
        start: usize,
        request: Request,
    ) -> Result<Option<Window>, EvalError> {
        self.source
            .as_ref()
            .map(|source| source.window(heap, start, request))
            .transpose()
    }
}

impl ConnState {
    pub(in crate::primitives) fn close_input(&mut self) {
        self.open = false;
        if self.input.retained.is_some() {
            self.read_buf = Vec::new();
        }
        self.input = FileInput::default();
    }

    pub(in crate::primitives) fn window(
        &self,
        heap: &mut Heap,
        request: Request,
    ) -> Result<Option<Window>, EvalError> {
        self.input.window(heap, self.cursor, request)
    }

    pub(in crate::primitives) fn remaining<'a>(&'a self, window: &'a Option<Window>) -> &'a [u8] {
        window.as_ref().map_or_else(
            || self.read_buf.get(self.cursor..).unwrap_or_default(),
            |w| &w.bytes,
        )
    }

    pub(super) fn input_len(&self, heap: &Heap) -> Result<usize, EvalError> {
        self.input
            .source
            .as_ref()
            .map_or_else(|| Ok(self.read_buf.len()), |s| s.len(heap).map_err(failed))
    }
}

pub(in crate::primitives) fn read_window(
    heap: &mut Heap,
    con: ValueId,
    request: Request,
) -> Result<Option<Window>, EvalError> {
    let cell = connection_cell(heap, con).ok_or(EvalError::TypeError("invalid connection"))?;
    let mut state = cell
        .0
        .try_borrow_mut()
        .map_err(|_| EvalError::TypeError("invalid connection"))?;
    if !state.open || !state.readable {
        return Ok(None);
    }
    state.begin_read();
    state.window(heap, request)
}

#[cfg(test)]
mod tests {
    use super::*;
    use r_core::vfile::{enable_browser_files, import_browser_file};

    #[test]
    fn windows_charge_their_actual_capacity_and_release_on_failure() {
        let mut heap = Heap::new();
        enable_browser_files(&mut heap);
        let mut data = vec![b'a'; 128 * 1024];
        data[4095] = b'\r';
        data[4096] = b'\n';
        data[4097] = 0;
        import_browser_file(&mut heap, "large", data).unwrap();
        let base = heap.payload_bytes();
        heap.limits.memory_cap_bytes = Some(base + 16 * 1024);
        let (file, plain) = FileInput::open(&mut heap, "/large", "r", false).unwrap();
        assert!(plain.is_empty());
        assert_eq!(heap.payload_bytes(), base);
        for (request, n) in [
            (Request::Lines(1), 4097),
            (Request::Strings(1), 4098),
            (Request::Bytes(1), 1),
        ] {
            let window = file.window(&mut heap, 0, request).unwrap().unwrap();
            assert_eq!(window.bytes.len(), n);
            assert_eq!(heap.payload_bytes(), base + window.bytes.capacity());
        }
        assert_eq!(heap.payload_bytes(), base);
        assert!(file.window(&mut heap, 0, Request::All).is_err());
        assert_eq!(heap.payload_bytes(), base);
        assert!(!heap.limits.memory_cap_tripped);
        let tail = file
            .window(&mut heap, 128 * 1024 - 1, Request::Bytes(usize::MAX))
            .unwrap()
            .unwrap();
        assert_eq!(tail.bytes, b"a");
    }

    #[test]
    fn inflated_bytes_stay_charged_until_the_reader_is_dropped() {
        use std::io::Write;
        let mut heap = Heap::new();
        enable_browser_files(&mut heap);
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        encoder.write_all(&[b'a'; 16384]).unwrap();
        import_browser_file(&mut heap, "z", encoder.finish().unwrap()).unwrap();
        let base = heap.payload_bytes();
        heap.limits.memory_cap_bytes = Some(base + 4096);
        assert!(FileInput::open(&mut heap, "/z", "r", false).is_err());
        assert_eq!(heap.payload_bytes(), base);
        heap.limits.memory_cap_bytes = Some(base + 65536);
        let (input, bytes) = FileInput::open(&mut heap, "/z", "r", false).unwrap();
        assert_eq!(bytes.len(), 16384);
        assert_eq!(heap.payload_bytes(), base + bytes.capacity());
        drop((input, bytes));
        assert_eq!(heap.payload_bytes(), base);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn fifo_is_rejected_without_waiting_for_a_writer() {
        use rustix::fs::{CWD, Mode, mkfifoat};
        let path = std::env::temp_dir().join(format!("rport-fifo-{}", std::process::id()));
        mkfifoat(CWD, &path, Mode::RUSR | Mode::WUSR).unwrap();
        let result = Source::open(&Heap::new(), path.to_str().unwrap());
        std::fs::remove_file(path).unwrap();
        assert!(matches!(result,Err(e) if e.kind()==io::ErrorKind::Unsupported));
    }
}
