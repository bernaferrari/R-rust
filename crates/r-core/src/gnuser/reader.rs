//! Buffered wire reader, stream framing header parser, and decode-time heap
//! node budget guards.

use super::decode::Translation;
use super::wire::{parse_real_token, version_text};
use super::{PersistentRestore, WireFormat};
use crate::heap::Heap;
use crate::id::ValueId;
use crate::intern::InternedStr;
use crate::object::RObject;
use std::io::BufRead;

/// One decoded item — character content materializes into the interner
/// side table exactly as GNU's CHARSXP arrangement, everything else into
/// heap objects.
pub(super) enum Item {
    Object(ValueId),
    Char(InternedStr),
}

pub(super) struct Reader<'a> {
    pub(super) public: bool,
    pub(super) warnings: Vec<String>,
    pub(super) error: Option<String>,
    pub(super) translate: Option<Translation>,
    pub(super) encoding: Option<String>,
    // Includes buffers for enclosing lists until their heap slots exist.
    pub(super) pending_bytes: usize,
    pub(super) string_expansion_remaining: usize,
    pub(super) input: &'a mut dyn BufRead,
    pub(super) len: usize,
    pub(super) word: [u8; 128],
    pub(super) pos: usize,
    pub(super) format: WireFormat,
    pub(super) refs: Vec<ValueId>,
    pub(super) persistent_resolver: Option<PersistentRestore<'a>>,
}

impl<'a> Reader<'a> {
    pub(super) fn new(
        heap: &Heap,
        input: &'a mut dyn BufRead,
        len: usize,
        pending_bytes: usize,
        persistent_resolver: Option<PersistentRestore<'a>>,
    ) -> Self {
        Self {
            input,
            len,
            pending_bytes,
            pos: 0,
            word: [0; 128],
            format: WireFormat::Xdr,
            refs: Vec::new(),
            persistent_resolver,
            public: false,
            warnings: Vec::new(),
            error: None,
            translate: None,
            encoding: None,
            string_expansion_remaining: heap.limits.memory_cap_bytes.map_or(1 << 20, |cap| {
                (cap.saturating_sub(heap.payload_bytes())
                    .saturating_sub(pending_bytes)
                    / 64)
                    .min(1 << 20)
            }),
        }
    }

    pub(super) fn header(&mut self) -> Option<StreamHeader> {
        self.format = match self.fixed::<2>()? {
            [b'A', _] => WireFormat::Ascii,
            [b'B', _] => WireFormat::Binary,
            [b'X', _] => WireFormat::Xdr,
            [b'\n', b'A'] => {
                self.in_char()?;
                WireFormat::Ascii
            }
            _ => return None,
        };
        let format = match self.format {
            WireFormat::Xdr => "xdr",
            WireFormat::Ascii | WireFormat::AsciiHex => "ascii",
            WireFormat::Binary => "binary",
        };
        let version = self.in_int()?;
        let writer = version_text(self.in_int()?);
        let minimum = self.in_int()?;
        let encoding = if version == 3 {
            let len = self.in_int()?;
            if !(0..=128).contains(&len) {
                return None;
            }
            let bytes = self.in_string(len as usize)?;
            if bytes.contains(&0) {
                return None;
            }
            Some(String::from_utf8(bytes).ok()?)
        } else {
            None
        };
        Some(StreamHeader {
            version,
            writer,
            minimum: (minimum >= 0).then(|| version_text(minimum)),
            format,
            encoding,
        })
    }

    fn peek(&mut self) -> Option<u8> {
        if self.pos == self.len {
            return None;
        }
        self.input.fill_buf().ok()?.first().copied()
    }

    fn in_char(&mut self) -> Option<u8> {
        let byte = self.peek()?;
        self.input.consume(1);
        self.pos += 1;
        Some(byte)
    }

    pub(super) fn read_into(&mut self, dst: &mut [u8]) -> Option<()> {
        let end = self.pos.checked_add(dst.len())?;
        if end > self.len {
            return None;
        }
        self.input.read_exact(dst).ok()?;
        self.pos = end;
        Some(())
    }

    fn fixed<const N: usize>(&mut self) -> Option<[u8; N]> {
        let mut dst = [0; N];
        self.read_into(&mut dst)?;
        Some(dst)
    }

    /// GNU InWord uses a 128-byte buffer for integers, reals and raw bytes.
    /// Keep the token across refills and consume one terminating separator.
    pub(super) fn in_word(&mut self) -> Option<&str> {
        while self.peek()?.is_ascii_whitespace() {
            self.in_char()?;
        }
        let mut n = 0;
        while self.pos < self.len {
            let b = self.in_char()?;
            if b.is_ascii_whitespace() {
                break;
            }
            if n == self.word.len() - 1 {
                return None;
            }
            self.word[n] = b;
            n += 1;
        }
        std::str::from_utf8(&self.word[..n]).ok()
    }

    /// A vector cannot contain more elements than the remaining wire data
    /// can encode. Admit both the new payload and its unfinished containers
    /// before reserving. Children can allocate while a parent is still local.
    pub(super) fn vector<T>(
        &mut self,
        heap: &Heap,
        len: usize,
        binary_width: usize,
        payload_width: usize,
    ) -> Option<Vec<T>> {
        let min_width = match self.format {
            WireFormat::Binary | WireFormat::Xdr => binary_width,
            WireFormat::Ascii | WireFormat::AsciiHex => 1,
        };
        if len > self.len.checked_sub(self.pos)? / min_width {
            return None;
        }
        let requested = self
            .pending_bytes
            .checked_add(len.checked_mul(payload_width)?)?;
        heap.check_allocation(requested, 1).ok()?;
        let mut values = Vec::new();
        values.try_reserve_exact(len).ok()?;
        self.pending_bytes = requested;
        Some(values)
    }

    pub(super) fn in_int(&mut self) -> Option<i32> {
        match self.format {
            WireFormat::Ascii | WireFormat::AsciiHex => {
                let word = self.in_word()?;
                if word == "NA" {
                    return Some(i32::MIN);
                }
                // scanf's %d leniency — a sign and digit prefix parses,
                // trailing junk ignored exactly as C arranges.
                let bytes = word.as_bytes();
                let mut end = 0;
                if end < bytes.len() && (bytes[end] == b'-' || bytes[end] == b'+') {
                    end += 1;
                }
                while end < bytes.len() && bytes[end].is_ascii_digit() {
                    end += 1;
                }
                if end == 0 || (end == 1 && !bytes[0].is_ascii_digit()) {
                    return None;
                }
                word[..end].parse().ok()
            }
            WireFormat::Binary => {
                let slice = self.fixed::<4>()?;
                Some(i32::from_ne_bytes(slice))
            }
            WireFormat::Xdr => {
                let slice = self.fixed::<4>()?;
                Some(i32::from_be_bytes(slice))
            }
        }
    }

    pub(super) fn in_real(&mut self) -> Option<f64> {
        match self.format {
            WireFormat::Ascii | WireFormat::AsciiHex => {
                let word = self.in_word()?;
                parse_real_token(word)
            }
            WireFormat::Binary => {
                let slice = self.fixed::<8>()?;
                Some(f64::from_bits(u64::from_ne_bytes(slice)))
            }
            WireFormat::Xdr => {
                let slice = self.fixed::<8>()?;
                Some(f64::from_bits(u64::from_be_bytes(slice)))
            }
        }
    }

    /// String content exactly as GNU's InString: ASCII containers skip
    /// leading whitespace then decode escapes for exactly length bytes;
    /// binary containers read raw.
    pub(super) fn in_string(&mut self, length: usize) -> Option<Vec<u8>> {
        match self.format {
            WireFormat::Ascii | WireFormat::AsciiHex => {
                if length == 0 {
                    return Some(Vec::new());
                }
                // Leading whitespace skips with one byte of lookahead
                // exactly as GNU's ungetc arrangement.
                while self.peek()?.is_ascii_whitespace() {
                    self.in_char()?;
                }
                // Escapes can only shrink the encoded string.
                if length > self.len.checked_sub(self.pos)? {
                    return None;
                }
                let mut out = Vec::new();
                out.try_reserve_exact(length).ok()?;
                while out.len() < length {
                    let c = self.in_char()?;
                    if c != b'\\' {
                        out.push(c);
                        continue;
                    }
                    let e = self.in_char()?;
                    match e {
                        b'n' => out.push(b'\n'),
                        b't' => out.push(b'\t'),
                        b'v' => out.push(0x0b),
                        b'b' => out.push(0x08),
                        b'r' => out.push(b'\r'),
                        b'f' => out.push(0x0c),
                        b'a' => out.push(0x07),
                        b'\\' => out.push(b'\\'),
                        b'?' => out.push(b'?'),
                        b'\'' => out.push(b'\''),
                        b'"' => out.push(b'"'),
                        b'0'..=b'7' => {
                            // Up to three octal digits exactly as GNU —
                            // the first digit already consumed.
                            let mut d = (e - b'0') as u32;
                            let mut count = 1;
                            while count < 3 {
                                match self.peek() {
                                    Some(digit @ b'0'..=b'7') => {
                                        d = d * 8 + (digit - b'0') as u32;
                                        self.in_char()?;
                                        count += 1;
                                    }
                                    _ => break,
                                }
                            }
                            out.push(d as u8);
                        }
                        other => out.push(other),
                    }
                }
                Some(out)
            }
            WireFormat::Binary | WireFormat::Xdr => {
                if length > self.len.checked_sub(self.pos)? {
                    return None;
                }
                let mut data = Vec::new();
                data.try_reserve_exact(length).ok()?;
                data.resize(length, 0);
                self.read_into(&mut data)?;
                Some(data)
            }
        }
    }
}

/// Read one length exactly as GNU's ReadLENGTH — the -1 split encoding
/// for long vectors, negative lengths otherwise rejected.
pub(super) fn read_length(reader: &mut Reader<'_>) -> Option<usize> {
    let len = reader.in_int()?;
    if len == -1 {
        let upper = reader.in_int()? as u32;
        let lower = reader.in_int()? as u32;
        if upper > 65536 {
            return None;
        }
        usize::try_from((u64::from(upper) << 32) | u64::from(lower)).ok()
    } else if len < 0 {
        None
    } else {
        Some(len as usize)
    }
}

impl Heap {
    // There is no evaluator checkpoint or collection while an RDS graph is
    // incomplete. Enforce the host's live-node budget before growing the arena,
    // including on the way back out of nested lists.
    pub(super) fn check_decode_node(&self) -> Option<()> {
        self.limits
            .node_cap
            .is_none_or(|cap| self.live_count() < cap)
            .then_some(())
    }

    pub(super) fn alloc_decoded(&mut self, body: RObject) -> Option<ValueId> {
        self.check_decode_node()?;
        Some(self.alloc(body))
    }
}

/// R_SerializeInfo consumes only the framing. It must not deserialize the
/// object, look up a package, or invoke a restore hook.
pub struct StreamHeader {
    pub version: i32,
    pub writer: String,
    pub minimum: Option<String>,
    pub format: &'static str,
    pub encoding: Option<String>,
}

pub fn stream_header(heap: &Heap, mut bytes: &[u8]) -> Option<(StreamHeader, usize)> {
    let len = bytes.len();
    let mut reader = Reader::new(heap, &mut bytes, len, 0, None);
    Some((reader.header()?, reader.pos))
}
