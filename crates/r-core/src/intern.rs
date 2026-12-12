#![forbid(unsafe_code)]
//! String and symbol interning.

use std::collections::HashMap;
use std::rc::Rc;

/// Interned string handle — cheap to copy, compare, and store per element.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct InternedStr(pub u32);

/// Interned symbol handle.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct SymId(pub u32);

/// The interner owns one copy of each distinct string. Symbol and string
/// namespaces are separate because symbols compare by identity semantics
/// while character vectors carry encoding baggage in the full migration.
/// GNU's encoding marks exactly as the CHARSXP lattice carries them —
/// the native/unknown default, UTF-8 and latin1 source marks, and the
/// bytes mark byte-oriented extraction arranges.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum EncMark {
    #[default]
    Unknown,
    Utf8,
    Latin1,
    Bytes,
}

/// One interned string exactly as GNU's CHARSXP arranges it: the
/// authoritative bytes plus the display text. Valid UTF-8 stores the
/// text once — its bytes are the text's own; invalid byte sequences
/// store the raw bytes with a lossy display fallback, keeping distinct
/// identities even when the lossy renderings collide.
#[derive(Debug, Clone)]
enum StoredStr {
    Valid(Rc<str>),
    Invalid(Rc<[u8]>, Rc<str>),
}

/// Decode R's latin1 marking exactly as GNU's UTF-8 translation arranges.
/// The C1 range follows the Windows-1252 supplement; bytes undefined there
/// render as GNU's visible `<xx>` sequences rather than control characters.
pub fn latin1_byte_is_defined(byte: u8) -> bool {
    !matches!(byte, 0x81 | 0x8d | 0x8f | 0x90 | 0x9d)
}

pub fn latin1_bytes_text(bytes: &[u8]) -> String {
    const CP1252: [Option<char>; 32] = [
        Some('€'),
        None,
        Some('‚'),
        Some('ƒ'),
        Some('„'),
        Some('…'),
        Some('†'),
        Some('‡'),
        Some('ˆ'),
        Some('‰'),
        Some('Š'),
        Some('‹'),
        Some('Œ'),
        None,
        Some('Ž'),
        None,
        None,
        Some('‘'),
        Some('’'),
        Some('“'),
        Some('”'),
        Some('•'),
        Some('–'),
        Some('—'),
        Some('˜'),
        Some('™'),
        Some('š'),
        Some('›'),
        Some('œ'),
        None,
        Some('ž'),
        Some('Ÿ'),
    ];
    let mut out = String::new();
    for &byte in bytes {
        match byte {
            0x80..=0x9f => {
                if let Some(mapped) = CP1252[(byte - 0x80) as usize] {
                    out.push(mapped);
                } else {
                    out.push_str(&format!("<{byte:02x}>"));
                }
            }
            _ => out.push(char::from(byte)),
        }
    }
    out
}

/// Parsed and serialized symbols can have different payloads, but GNU
/// stores a single S4 marker on the installed name for the session.
#[derive(Debug)]
struct SymbolEntry {
    id: SymId,
    s4: bool,
}

#[derive(Debug, Default)]
pub struct SymbolInterner {
    symbols: Vec<Rc<str>>,
    symbol_index: HashMap<Rc<str>, SymbolEntry>,
    strings: Vec<StoredStr>,
    string_index: HashMap<Rc<str>, InternedStr>,
    byte_index: HashMap<Rc<[u8]>, InternedStr>,
    enc_marks: Vec<EncMark>,
    // GNU's CHARSXP marking exactly — a marked handle dedups by the
    // canonical content handle and the mark, the marks themselves
    // immutable once the handle exists.
    marked_index: HashMap<(InternedStr, EncMark), InternedStr>,
}

impl SymbolInterner {
    pub fn new() -> SymbolInterner {
        SymbolInterner::default()
    }

    pub fn intern_symbol(&mut self, name: &str) -> SymId {
        if let Some(entry) = self.symbol_index.get(name) {
            return entry.id;
        }
        let rc: Rc<str> = Rc::from(name);
        let id = SymId(self.symbols.len() as u32);
        self.symbols.push(rc.clone());
        self.symbol_index.insert(rc, SymbolEntry { id, s4: false });
        id
    }

    pub fn symbol_name(&self, id: SymId) -> &str {
        &self.symbols[id.0 as usize]
    }

    pub fn symbol_is_s4(&self, id: SymId) -> bool {
        self.symbol_index[self.symbol_name(id)].s4
    }

    pub fn set_symbol_s4(&mut self, id: SymId, flag: bool) {
        let name = &self.symbols[id.0 as usize];
        self.symbol_index
            .get_mut(name)
            .expect("installed symbol")
            .s4 = flag;
    }

    pub fn intern_string(&mut self, text: &str) -> InternedStr {
        if let Some(id) = self.string_index.get(text) {
            return *id;
        }
        let rc: Rc<str> = Rc::from(text);
        let id = InternedStr(self.strings.len() as u32);
        self.strings.push(StoredStr::Valid(rc.clone()));
        self.string_index.insert(rc, id);
        // The default mark exactly as GNU arranges — non-ASCII valid
        // input reads UTF-8, plain ASCII native.
        let mark = if text.is_ascii() {
            EncMark::Unknown
        } else {
            EncMark::Utf8
        };
        self.enc_marks.push(mark);
        id
    }

    /// The byte-exact entry exactly as rawToChar's lattice arranges:
    /// valid UTF-8 dedups through the text index; invalid sequences
    /// dedup by raw content in the byte index, retaining a distinct
    /// identity even when the lossy display equals another string's.
    pub fn intern_bytes(&mut self, bytes: &[u8]) -> InternedStr {
        match std::str::from_utf8(bytes) {
            Ok(text) => self.intern_string(text),
            Err(_) => {
                if let Some(id) = self.byte_index.get(bytes) {
                    return *id;
                }
                let rc: Rc<[u8]> = Rc::from(bytes);
                let lossy: Rc<str> = Rc::from(String::from_utf8_lossy(bytes).as_ref());
                let id = InternedStr(self.strings.len() as u32);
                self.strings.push(StoredStr::Invalid(rc.clone(), lossy));
                self.byte_index.insert(rc, id);
                self.enc_marks.push(EncMark::Unknown);
                id
            }
        }
    }

    /// The authoritative bytes exactly as GNU's CHAR() arrangement —
    /// valid strings read their text's bytes, invalid strings the raw
    /// retained sequence.
    pub fn string_bytes(&self, id: InternedStr) -> &[u8] {
        match &self.strings[id.0 as usize] {
            StoredStr::Valid(text) => text.as_bytes(),
            StoredStr::Invalid(bytes, _) => bytes,
        }
    }

    /// Whether the string round-trips as valid UTF-8 exactly — the
    /// validUTF8 lattice's per-element answer.
    pub fn string_is_valid_utf8(&self, id: InternedStr) -> bool {
        matches!(self.strings[id.0 as usize], StoredStr::Valid(_))
    }

    pub fn enc_mark(&self, id: InternedStr) -> EncMark {
        self.enc_marks
            .get(id.0 as usize)
            .copied()
            .unwrap_or_default()
    }

    /// The marked variant exactly as Encoding<- arranges — the answer is
    /// always a handle whose mark already matches, either the canonical
    /// content handle when its mark agrees or a deduplicated marked
    /// handle sharing the stored bytes and text. Marks normalize exactly
    /// as GNU arranges: pure-ASCII content is encoding-neutral, reading
    /// unknown regardless of the requested mark. Pre-existing handles
    /// never change — the metadata never leaks across unrelated values
    /// sharing text.
    pub fn intern_bytes_marked(&mut self, bytes: &[u8], mark: EncMark) -> InternedStr {
        let mark = if bytes.iter().all(|b| *b < 0x80) {
            EncMark::Unknown
        } else {
            mark
        };
        let canonical = self.intern_bytes(bytes);
        if self.enc_mark(canonical) == mark {
            return canonical;
        }
        if let Some(id) = self.marked_index.get(&(canonical, mark)) {
            return *id;
        }
        let stored = self.strings[canonical.0 as usize].clone();
        let id = InternedStr(self.strings.len() as u32);
        self.strings.push(stored);
        self.enc_marks.push(mark);
        self.marked_index.insert((canonical, mark), id);
        id
    }

    /// The text-marked convenience exactly as intern_bytes_marked over
    /// valid UTF-8 arranges.
    pub fn intern_string_marked(&mut self, text: &str, mark: EncMark) -> InternedStr {
        self.intern_bytes_marked(text.as_bytes(), mark)
    }

    /// Text in the runtime's UTF-8 locale. R's latin1 translation uses the
    /// Windows-1252 supplement in the C1 range, rendering undefined bytes in
    /// GNU's `<xx>` notation. Callers decide whether a bytes-tagged input is legal.
    pub fn utf8_text(&self, id: InternedStr) -> std::borrow::Cow<'_, str> {
        if self.enc_mark(id) == EncMark::Latin1 {
            latin1_bytes_text(self.string_bytes(id)).into()
        } else {
            self.string_text(id).into()
        }
    }

    pub fn string_text(&self, id: InternedStr) -> &str {
        match &self.strings[id.0 as usize] {
            StoredStr::Valid(text) => text,
            StoredStr::Invalid(_, lossy) => lossy,
        }
    }

    pub fn symbol_count(&self) -> usize {
        self.symbols.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interning_is_stable_and_deduplicating() {
        let mut interner = SymbolInterner::new();
        let a = interner.intern_symbol("alpha");
        let b = interner.intern_symbol("beta");
        assert_eq!(interner.intern_symbol("alpha"), a);
        assert_ne!(a, b);
        assert_eq!(interner.symbol_name(a), "alpha");
        assert_eq!(interner.symbol_count(), 2);

        let s = interner.intern_string("hello");
        assert_eq!(interner.intern_string("hello"), s);
        assert_eq!(interner.string_text(s), "hello");
    }
}
