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
/// GNU's encoding marks exactly as the CHARSXP representation carries them —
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
    text: Rc<str>,
    print_name: Option<InternedStr>,
    s4: bool,
}

/// Lazily populated IDs for hot built-in symbols so callers compare integers
/// instead of dereferencing symbol names.
#[derive(Debug, Default, Clone, Copy)]
struct CommonSyms {
    dots: Option<SymId>,
    empty: Option<SymId>,
    class: Option<SymId>,
    dim: Option<SymId>,
    names: Option<SymId>,
    dimnames: Option<SymId>,
    row_names: Option<SymId>,
    tsp: Option<SymId>,
    levels: Option<SymId>,
    s3_class: Option<SymId>,
}

impl CommonSyms {
    fn record(&mut self, name: &str, id: SymId) {
        match name {
            "..." => self.dots = Some(id),
            "" => self.empty = Some(id),
            "class" => self.class = Some(id),
            "dim" => self.dim = Some(id),
            "names" => self.names = Some(id),
            "dimnames" => self.dimnames = Some(id),
            "row.names" => self.row_names = Some(id),
            "tsp" => self.tsp = Some(id),
            "levels" => self.levels = Some(id),
            ".S3Class" => self.s3_class = Some(id),
            _ => {}
        }
    }

    fn get(&self, name: &str) -> Option<Option<SymId>> {
        match name {
            "..." => Some(self.dots),
            "" => Some(self.empty),
            "class" => Some(self.class),
            "dim" => Some(self.dim),
            "names" => Some(self.names),
            "dimnames" => Some(self.dimnames),
            "row.names" => Some(self.row_names),
            "tsp" => Some(self.tsp),
            "levels" => Some(self.levels),
            ".S3Class" => Some(self.s3_class),
            _ => None,
        }
    }
}

#[derive(Debug, Default)]
pub struct SymbolInterner {
    symbols: Vec<SymbolEntry>,
    symbol_index: HashMap<Rc<str>, SymId>,
    byte_symbols: HashMap<Rc<[u8]>, SymId>,
    common: CommonSyms,
    strings: Vec<StoredStr>,
    // A bounded prefix of decimal labels, indexed from one. The strings
    // themselves already live in this session's interner.
    row_labels: Vec<InternedStr>,
    string_index: HashMap<Rc<str>, InternedStr>,
    byte_index: HashMap<Rc<[u8]>, InternedStr>,
    enc_marks: Vec<EncMark>,
    // GNU's CHARSXP marking exactly — a marked handle dedups by the
    // canonical content handle and the mark, the marks themselves
    // immutable once the handle exists.
    marked_index: HashMap<(InternedStr, EncMark), InternedStr>,
    retained_charges: Vec<crate::heap::DiagnosticCharge>,
}

impl SymbolInterner {
    pub fn new() -> SymbolInterner {
        SymbolInterner::default()
    }

    /// Look up a text symbol without installing a name that may never be bound.
    pub fn find_symbol(&self, name: &str) -> Option<SymId> {
        self.symbol_index.get(name).copied()
    }

    pub fn intern_symbol(&mut self, name: &str) -> SymId {
        if let Some(Some(id)) = self.common.get(name) {
            return id;
        }
        if let Some(&id) = self.symbol_index.get(name) {
            return id;
        }
        self.insert_text_symbol(Rc::from(name), None)
    }

    /// Return the cached [`SymId`] for a hot built-in symbol name if already interned.
    #[inline]
    pub fn cached_symbol(&self, name: &str) -> Option<SymId> {
        self.common.get(name).flatten()
    }

    /// Fast-path integer check for whether `id` is the `"..."` symbol.
    #[inline]
    pub fn is_dots(&self, id: SymId) -> bool {
        self.common.dots == Some(id)
    }

    /// Fast-path integer check for whether `id` is the empty `""` symbol.
    #[inline]
    pub fn is_empty_symbol(&self, id: SymId) -> bool {
        self.common.empty == Some(id)
    }

    fn insert_text_symbol(&mut self, text: Rc<str>, print_name: Option<InternedStr>) -> SymId {
        assert!(
            self.symbols.len() < u32::MAX as usize,
            "symbol table exceeded u32::MAX"
        );
        let id = SymId(self.symbols.len() as u32);
        self.common.record(&text, id);
        self.symbol_index.insert(text.clone(), id);
        self.symbols.push(SymbolEntry {
            text,
            print_name,
            s4: false,
        });
        id
    }

    /// The first installation fixes PRINTNAME. Native bytes which are
    /// not UTF-8 must stay distinct from each other and from U+FFFD.
    pub fn intern_native_symbol(&mut self, name: InternedStr) -> SymId {
        match self.strings[name.0 as usize].clone() {
            StoredStr::Valid(text) => {
                if let Some(&id) = self.symbol_index.get(&text) {
                    return id;
                }
                self.insert_text_symbol(text, Some(name))
            }
            StoredStr::Invalid(bytes, text) => {
                if let Some(&id) = self.byte_symbols.get(&bytes) {
                    return id;
                }
                assert!(
                    self.symbols.len() < u32::MAX as usize,
                    "symbol table exceeded u32::MAX"
                );
                let id = SymId(self.symbols.len() as u32);
                self.byte_symbols.insert(bytes, id);
                self.symbols.push(SymbolEntry {
                    text,
                    print_name: Some(name),
                    s4: false,
                });
                id
            }
        }
    }

    pub fn symbol_print_name(&mut self, id: SymId) -> InternedStr {
        if let Some(name) = self.symbols[id.0 as usize].print_name {
            return name;
        }
        let name = self.intern_string(&self.shared_symbol_name(id));
        self.symbols[id.0 as usize].print_name = Some(name);
        name
    }

    pub(crate) fn shared_symbol_name(&self, id: SymId) -> Rc<str> {
        Rc::clone(&self.symbols[id.0 as usize].text)
    }

    pub fn symbol_name(&self, id: SymId) -> &str {
        &self.symbols[id.0 as usize].text
    }

    pub fn symbol_is_s4(&self, id: SymId) -> bool {
        self.symbols[id.0 as usize].s4
    }

    pub fn set_symbol_s4(&mut self, id: SymId, flag: bool) {
        self.symbols[id.0 as usize].s4 = flag;
    }

    /// Repeated conversions of automatic data-frame row names can reuse
    /// existing handles. Only cache consecutive requests, never fill gaps.
    pub fn intern_integer(&mut self, value: i32) -> InternedStr {
        let index = value.wrapping_sub(1) as usize;
        if let Some(&id) = self.row_labels.get(index) {
            return id;
        }
        let id = self.intern_string(&value.to_string());
        if index == self.row_labels.len() && index < 4096 {
            self.row_labels.push(id);
        }
        id
    }

    pub fn intern_string(&mut self, text: &str) -> InternedStr {
        if let Some(id) = self.string_index.get(text) {
            return *id;
        }
        let rc: Rc<str> = Rc::from(text);
        assert!(
            self.strings.len() < u32::MAX as usize,
            "string table exceeded u32::MAX"
        );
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

    /// The byte-exact entry exactly as rawToChar's behavior arranges:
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
                self.insert_invalid(bytes, &String::from_utf8_lossy(bytes))
            }
        }
    }

    fn insert_invalid(&mut self, bytes: &[u8], lossy: &str) -> InternedStr {
        let rc: Rc<[u8]> = Rc::from(bytes);
        assert!(
            self.strings.len() < u32::MAX as usize,
            "string table exceeded u32::MAX"
        );
        let id = InternedStr(self.strings.len() as u32);
        self.strings
            .push(StoredStr::Invalid(rc.clone(), Rc::from(lossy)));
        self.byte_index.insert(rc, id);
        self.enc_marks.push(EncMark::Unknown);
        id
    }

    /// Hold the temporary rendering and its interned copy concurrently.
    pub fn intern_owned_text(
        &mut self,
        heap: &mut crate::heap::Heap,
        text: String,
    ) -> Result<InternedStr, crate::eval::EvalError> {
        let _workspace = heap.reserve_diagnostic(text.capacity())?;
        self.intern_retained_bytes(heap, text.as_bytes())
    }

    /// Reuse a canonical field without revalidating UTF-8 or reserving
    /// temporary storage for an already borrowed string.
    pub fn intern_borrowed_text(
        &mut self,
        heap: &mut crate::heap::Heap,
        text: &str,
    ) -> Result<InternedStr, crate::eval::EvalError> {
        if let Some(&id) = self.string_index.get(text) {
            return Ok(id);
        }
        self.intern_retained_bytes(heap, text.as_bytes())
    }

    /// The interner can outlive the call and even its original heap.
    /// Conditions and converted character results share backing storage,
    /// so only new content needs admission.
    pub(crate) fn intern_retained_bytes(
        &mut self,
        heap: &mut crate::heap::Heap,
        bytes: &[u8],
    ) -> Result<InternedStr, crate::eval::EvalError> {
        use crate::eval::EvalError;
        let (id, charge) = if let Ok(text) = std::str::from_utf8(bytes) {
            if let Some(&id) = self.string_index.get(text) {
                return Ok(id);
            }
            let hold = heap.reserve_diagnostic(bytes.len())?;
            (self.intern_string(text), hold)
        } else {
            if let Some(&id) = self.byte_index.get(bytes) {
                return Ok(id);
            }
            // The raw key and its Unicode projection are separate Rc
            // allocations. Measure exactly one replacement scalar per
            // invalid UTF-8 chunk, without allocating the projection first.
            const TOO_LARGE: EvalError = EvalError::TypeError("allocation is too large");
            let size = bytes
                .utf8_chunks()
                .try_fold(0usize, |size, chunk| {
                    let size = size.checked_add(chunk.valid().len())?;
                    size.checked_add(if chunk.invalid().is_empty() {
                        0
                    } else {
                        char::REPLACEMENT_CHARACTER.len_utf8()
                    })
                })
                .ok_or(TOO_LARGE)?;
            let hold = heap.reserve_diagnostic(bytes.len().checked_add(size).ok_or(TOO_LARGE)?)?;
            heap.check_allocation(size, 1)?;
            let mut display = String::new();
            display.try_reserve_exact(size).map_err(|_| TOO_LARGE)?;
            let _temporary = heap.reserve_diagnostic(display.capacity())?;
            for chunk in bytes.utf8_chunks() {
                display.push_str(chunk.valid());
                if !chunk.invalid().is_empty() {
                    display.push(char::REPLACEMENT_CHARACTER);
                }
            }
            (self.insert_invalid(bytes, &display), hold)
        };
        charge.retain_in(&mut self.retained_charges);
        Ok(id)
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
    /// validUTF8 predicate's per-element answer.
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
        let canonical = self.intern_bytes(bytes);
        self.with_mark(canonical, mark)
    }

    /// Admit any new backing bytes while the caller's result vector and
    /// conversion buffer are still live outside the heap. The temporary
    /// charge leaves on either exit. New content stays charged until drop.
    pub fn intern_bytes_marked_checked(
        &mut self,
        heap: &mut crate::heap::Heap,
        bytes: &[u8],
        mark: EncMark,
        workspace_bytes: usize,
    ) -> Result<InternedStr, crate::eval::EvalError> {
        let _workspace = heap.reserve_diagnostic(workspace_bytes)?;
        let canonical = self.intern_retained_bytes(heap, bytes)?;
        Ok(self.with_mark(canonical, mark))
    }

    fn with_mark(&mut self, canonical: InternedStr, mark: EncMark) -> InternedStr {
        let mark = if self.string_bytes(canonical).is_ascii() {
            EncMark::Unknown
        } else {
            mark
        };
        if self.enc_mark(canonical) == mark {
            return canonical;
        }
        if let Some(id) = self.marked_index.get(&(canonical, mark)) {
            return *id;
        }
        let stored = self.strings[canonical.0 as usize].clone();
        assert!(
            self.strings.len() < u32::MAX as usize,
            "string table exceeded u32::MAX"
        );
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

    /// Keep the backing string alive while interning slices of it. A lossy
    /// projection must never be used for splitting invalid byte strings.
    pub fn shared_ascii(&self, id: InternedStr) -> Option<Rc<str>> {
        match &self.strings[id.0 as usize] {
            StoredStr::Valid(text) if text.is_ascii() => Some(text.clone()),
            _ => None,
        }
    }

    pub fn string_text(&self, id: InternedStr) -> &str {
        match &self.strings[id.0 as usize] {
            StoredStr::Valid(text) => text,
            StoredStr::Invalid(_, lossy) => lossy,
        }
    }

    pub fn string_count(&self) -> usize {
        self.strings.len()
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

    #[test]
    fn native_symbols_use_the_original_bytes_for_identity_and_printing() {
        let mut names = SymbolInterner::new();
        let a = names.intern_bytes(b"\xfe");
        let b = names.intern_bytes(b"\xff");
        let first = names.intern_native_symbol(a);
        let second = names.intern_native_symbol(b);
        let replacement = names.intern_symbol("�");
        assert_ne!(first, second);
        assert_ne!(second, replacement);
        assert_eq!(first, names.intern_native_symbol(a));
        assert_eq!(names.symbol_print_name(first), a);
        assert_eq!(names.symbol_print_name(second), b);
        names.set_symbol_s4(first, true);
        assert!(names.symbol_is_s4(first));
        assert!(!names.symbol_is_s4(second));
        assert!(!names.symbol_is_s4(replacement));
        let native = names.intern_string_marked("olé", EncMark::Unknown);
        let symbol = names.intern_native_symbol(native);
        assert_eq!(symbol, names.intern_symbol("olé"));
        assert_eq!(names.symbol_print_name(symbol), native);
    }

    #[test]
    fn diagnostic_text_is_charged_once_until_the_interner_drops() {
        use crate::heap::Heap;
        let mut names = SymbolInterner::new();
        let mut first = Heap::new();
        let mut second = Heap::new();
        let base = first.payload_bytes();
        let other = second.payload_bytes();
        first.limits.memory_cap_bytes = Some(base + 5);
        let id = names.intern_retained_bytes(&mut first, b"first").unwrap();
        assert_eq!(first.payload_bytes(), base + 5);
        assert_eq!(names.intern_retained_bytes(&mut second, b"first"), Ok(id));
        assert_eq!(second.payload_bytes(), other);
        assert!(names.intern_retained_bytes(&mut first, b"second").is_err());
        let next = names.intern_retained_bytes(&mut second, b"second").unwrap();
        assert_eq!(names.string_text(next), "second");
        let old = std::mem::take(&mut first);
        names.intern_retained_bytes(&mut second, b"third").unwrap();
        assert_eq!(names.retained_charges.len(), 2);
        assert_eq!(old.payload_bytes(), base + 5);
        assert_eq!(second.payload_bytes(), other + 11);
        drop(names);
        assert_eq!(old.payload_bytes(), base);
        assert_eq!(second.payload_bytes(), other);
    }

    #[test]
    fn invalid_diagnostic_admits_raw_and_lossy_bytes_with_temporary_space() {
        let mut names = SymbolInterner::new();
        let mut heap = crate::heap::Heap::new();
        let base = heap.payload_bytes();
        let input = b"a\xffb\xe2\x82";
        let display = String::from_utf8_lossy(input);
        let live = input.len() + display.len();
        heap.limits.memory_cap_bytes = Some(base + live);
        assert!(names.intern_retained_bytes(&mut heap, input).is_err());
        assert_eq!(heap.payload_bytes(), base);
        assert!(names.byte_index.is_empty());
        heap.limits.memory_cap_bytes = Some(base + live + display.len());
        let id = names.intern_retained_bytes(&mut heap, input).unwrap();
        assert_eq!(names.string_bytes(id), input);
        assert_eq!(names.string_text(id), display.as_ref());
        assert_eq!(heap.payload_bytes(), base + live);
        assert_eq!(names.intern_retained_bytes(&mut heap, input), Ok(id));
        drop(names);
        assert_eq!(heap.payload_bytes(), base);
    }

    #[test]
    fn converted_strings_share_condition_storage_and_release_workspace() {
        let mut names = SymbolInterner::new();
        let mut heap = crate::heap::Heap::new();
        let base = heap.payload_bytes();
        let bytes = "é".as_bytes();
        heap.limits.memory_cap_bytes = Some(base + 10);
        assert!(
            names
                .intern_bytes_marked_checked(&mut heap, bytes, EncMark::Bytes, 9)
                .is_err()
        );
        assert_eq!(heap.payload_bytes(), base);
        let marked = names
            .intern_bytes_marked_checked(&mut heap, bytes, EncMark::Bytes, 8)
            .unwrap();
        assert_eq!(names.enc_mark(marked), EncMark::Bytes);
        assert_eq!(heap.payload_bytes(), base + 2);
        let canonical = names.intern_retained_bytes(&mut heap, bytes).unwrap();
        assert_ne!(marked, canonical);
        assert_eq!(names.enc_mark(canonical), EncMark::Utf8);
        assert_eq!(
            names
                .intern_bytes_marked_checked(&mut heap, bytes, EncMark::Latin1, 8)
                .map(|id| names.enc_mark(id)),
            Ok(EncMark::Latin1)
        );
        assert_eq!(heap.payload_bytes(), base + 2);
        drop(names);
        assert_eq!(heap.payload_bytes(), base);
    }
}
