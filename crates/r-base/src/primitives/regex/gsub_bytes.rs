use super::perl::PerlCaptures;
use super::positions::{MatchRows, WideSubstitution, translation_warning, tre_wide_substitution};
use super::*;

pub(super) fn regex_scalar_operand_id(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    label: &str,
    caller_env: ValueId,
) -> Result<r_core::intern::InternedStr, RSignal> {
    let (first, multiple) = match heap.object(value) {
        Some(RObject::String(vals)) if !vals.is_empty() => (vals[0], vals.len() > 1),
        _ => return Err(EvalError::Condition(format!("invalid '{label}' argument")).into()),
    };
    if multiple {
        signal_warning(
            heap,
            interner,
            &format!("argument '{label}' has length > 1 and only the first element will be used"),
            caller_env,
        )?;
    }
    Ok(first)
}

pub(super) fn bytes_regex_is_literal(bytes: &[u8]) -> bool {
    !bytes.iter().any(|b| b".^$*+?()[]{}|\\".contains(b))
}

pub(super) fn escape_literal_bytes_regex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().saturating_mul(2));
    for &b in bytes {
        if b".^$*+?()[]{}|\\".contains(&b) {
            out.push('\\');
        }
        out.push(char::from(b));
    }
    out
}

/// One scalar in the mapped string represents one original byte. Captures
/// can precede or follow the match (lookaround), so a forward-only cursor
/// is insufficient. Store one count and a start-bit mask per 64 bytes.
struct ByteOffsets {
    blocks: Vec<(usize, u64)>,
    _charge: WorkspaceCharge,
}

impl ByteOffsets {
    fn new(heap: &mut Heap, mapped: &str, original_len: usize) -> Result<Self, EvalError> {
        let count = if mapped.len() == original_len {
            0 // ASCII offsets already coincide.
        } else {
            mapped.len().div_ceil(64)
        };
        let (mut blocks, charge) = workspace_vec(heap, count)?;
        let mut before = 0;
        for (index, chunk) in mapped.as_bytes().chunks(64).take(count).enumerate() {
            if index.is_multiple_of(512) {
                heap.check_numerical_limits()?;
            }
            let mut starts = 0u64;
            for (bit, &byte) in chunk.iter().enumerate() {
                if byte & 0xc0 != 0x80 {
                    starts |= 1 << bit;
                }
            }
            blocks.push((before, starts));
            before += starts.count_ones() as usize;
        }
        Ok(Self {
            blocks,
            _charge: charge,
        })
    }

    fn position(&self, offset: usize) -> usize {
        if offset == 0 || self.blocks.is_empty() {
            return offset;
        }
        // Look up the last byte of the prefix, including the case where
        // the subject ends exactly on a block boundary.
        let last = offset - 1;
        let (before, starts) = self.blocks[last / 64];
        before + (starts << (63 - last % 64)).count_ones() as usize
    }
}

fn byte_snapshot(
    heap: &mut Heap,
    interner: &SymbolInterner,
    id: InternedStr,
) -> Result<(Vec<u8>, WorkspaceCharge), EvalError> {
    let bytes = interner.string_bytes(id);
    let (mut out, charge) = workspace_vec(heap, bytes.len())?;
    out.extend_from_slice(bytes);
    Ok((out, charge))
}

fn expand_perl_replacement_bytes(
    heap: &mut Heap,
    replacement: &[u8],
    subject: &[u8],
    offsets: &ByteOffsets,
    caps: &PerlCaptures<'_>,
    out: &mut ReplacementOutput,
) -> Result<(), EvalError> {
    let mut mode = None;
    let mut index = 0;
    while index < replacement.len() {
        let byte = replacement[index];
        index += 1;
        if byte != b'\\' {
            out.append(heap, &[byte])?;
            continue;
        }
        let Some(&escaped) = replacement.get(index) else {
            break;
        };
        index += 1;
        match escaped {
            b'U' | b'L' => mode = Some(escaped),
            b'E' => mode = None,
            d @ b'1'..=b'9' => {
                if let Some(group) = caps.get((d - b'0') as usize) {
                    let start = offsets.position(group.start());
                    let end = offsets.position(group.end());
                    let capture = &subject[start..end];
                    let start = out.bytes.len();
                    out.append(heap, capture)?;
                    match mode {
                        Some(b'U') => out.bytes[start..].make_ascii_uppercase(),
                        Some(b'L') => out.bytes[start..].make_ascii_lowercase(),
                        _ => {}
                    }
                }
            }
            // PCRE's replacement adjuster copies any other escaped byte
            // verbatim and drops a terminal backslash.
            other => out.append(heap, &[other])?,
        }
    }
    Ok(())
}

pub(super) fn expand_tre_replacement_bytes(
    heap: &mut Heap,
    replacement: &[u8],
    subject: &[u8],
    captures: &[Option<(usize, usize)>],
    out: &mut ReplacementOutput,
) -> Result<(), EvalError> {
    let mut index = 0usize;
    while index < replacement.len() {
        let byte = replacement[index];
        index += 1;
        if byte != b'\\' {
            out.append(heap, &[byte])?;
            continue;
        }
        let Some(&escaped) = replacement.get(index) else {
            break;
        };
        index += 1;
        match escaped {
            d @ b'1'..=b'9' => {
                if let Some(Some((start, end))) = captures.get((d - b'0') as usize) {
                    out.append(heap, &subject[*start..*end])?;
                }
            }
            // TRE's replacement adjuster copies every non-digit escape
            // verbatim; a terminal backslash drops away.
            other => out.append(heap, &[other])?,
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
pub(super) struct ByteReplacement {
    pub(super) id: r_core::InternedStr,
    pub(super) mark: r_core::intern::EncMark,
}

/// Byte-oriented POSIX substitution. Mapping every native byte to the
/// same-numbered scalar makes the pure-Rust POSIX engine's character
/// positions coincide exactly with byte positions, so invalid native bytes
/// never pass through UTF-8 lossy decoding. This is GNU's useBytes behavior
/// for the ERE subset the tagged-NFA capture engine implements.
pub(super) fn posix_bytes_substitute(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    pattern_text: &str,
    ignore_case: bool,
    replacement_id: ByteReplacement,
    originals: &[r_core::intern::InternedStr],
    op: PrimitiveId,
) -> Result<Vec<r_core::intern::InternedStr>, RSignal> {
    let regex = r_core::regex::SessionPattern::captures_with_case(heap, pattern_text, ignore_case)?;
    let (replacement, _replacement) = byte_snapshot(heap, interner, replacement_id.id)?;
    let replacement_missing = replacement == b"\0NA";
    let mut out = Vec::with_capacity(originals.len());
    for &original in originals {
        let (subject, _subject) = byte_snapshot(heap, interner, original)?;
        if subject == b"\0NA" {
            out.push(original);
            continue;
        }
        let (mut mapped, _mapped) = workspace_vec::<char>(heap, subject.len())?;
        mapped.extend(subject.iter().copied().map(char::from));
        let mut result = ReplacementOutput::default();
        let mut copied = 0usize;
        let mut cursor = 0usize;
        let mut last_end = None;
        let mut missing = false;
        while cursor <= mapped.len() {
            heap.check_numerical_limits()?;
            let Some(found) = regex.find_captures(&mapped, cursor).map_err(|_| {
                EvalError::Condition("regular expression is too complex".to_string())
            })?
            else {
                break;
            };
            let start = found.start;
            let end = found.end;
            if replacement_missing {
                missing = true;
                break;
            }
            result.append(heap, &subject[copied..start])?;
            if last_end != Some(end) {
                expand_tre_replacement_bytes(
                    heap,
                    &replacement,
                    &subject,
                    &found.captures,
                    &mut result,
                )?;
                last_end = Some(end);
            }
            copied = end;
            if op == SUB_FN {
                break;
            }
            if copied >= subject.len() {
                break;
            }
            if start == end {
                // GNU's empty-match loop emits the byte at the empty match
                // verbatim before searching again after it.
                result.append(heap, &[subject[copied]])?;
                copied += 1;
            }
            cursor = copied;
        }
        result.append(heap, &subject[copied.min(subject.len())..])?;
        out.push(if missing {
            interner.intern_bytes(b"\0NA")
        } else if last_end.is_none() {
            original
        } else {
            result.store(heap, interner, replacement_id.mark)?
        });
    }
    Ok(out)
}

#[derive(Clone, Copy)]
pub(super) enum BytesReplacementMode {
    Perl,
    Tre,
    Fixed,
}

/// Replacement can leave an incomplete original scalar on either side
/// of a match. Retain the exact bytes until interning, checking growth
/// before allocation even for repeated capture expansion.
#[derive(Default)]
pub(super) struct ReplacementOutput {
    bytes: Vec<u8>,
    charge: Option<WorkspaceCharge>,
}

impl ReplacementOutput {
    /// Keep small scratch buffers charged and reuse them across subjects.
    /// Release larger allocations before processing another subject.
    pub(super) fn reset(&mut self) {
        if self.bytes.capacity() > 4096 {
            *self = Self::default();
        } else {
            self.bytes.clear();
        }
    }

    pub(super) fn append(&mut self, heap: &mut Heap, bytes: &[u8]) -> Result<(), EvalError> {
        let n = self.bytes.len().saturating_add(bytes.len());
        if n > self.bytes.capacity() {
            heap.check_numerical_limits()?;
            MatchRows::grow(heap, &mut self.bytes, &mut self.charge, n.max(8))?;
        }
        self.bytes.extend_from_slice(bytes);
        Ok(())
    }

    pub(super) fn store(
        &self,
        heap: &mut Heap,
        interner: &mut SymbolInterner,
        mark: r_core::intern::EncMark,
    ) -> Result<InternedStr, EvalError> {
        // The temporary bytes are already charged. The interner takes
        // a separate ticket only when it creates a new retained value.
        interner.intern_bytes_marked_checked(heap, &self.bytes, mark, 0)
    }

    pub(super) fn expand(
        &mut self,
        heap: &mut Heap,
        replacement: &str,
        caps: &PerlCaptures<'_>,
    ) -> Result<(), EvalError> {
        let mut mode = None;
        let mut chars = replacement.chars();
        while let Some(ch) = chars.next() {
            let ch = if ch == '\\' {
                match chars.next() {
                    Some(c @ ('U' | 'L')) => {
                        mode = Some(c);
                        continue;
                    }
                    Some('E') => {
                        mode = None;
                        continue;
                    }
                    Some(d @ '1'..='9') => {
                        if let Some(group) = caps.get(d as usize - '0' as usize) {
                            if let Some(case) = mode {
                                let Ok(text) = std::str::from_utf8(group.text) else {
                                    return Err(EvalError::ByteCondition(
                                        super::super::strings::casing_message(heap, group.text)?,
                                    ));
                                };
                                for c in text.chars() {
                                    let converted = if case == 'U' {
                                        r_core::unicode_case::simple_uppercase(c)
                                    } else {
                                        r_core::unicode_case::simple_lowercase(c)
                                    };
                                    self.append(
                                        heap,
                                        converted.encode_utf8(&mut [0; 4]).as_bytes(),
                                    )?;
                                }
                            } else {
                                self.append(heap, group.text)?;
                            }
                        }
                        continue;
                    }
                    Some(c) => c,
                    None => break,
                }
            } else {
                ch
            };
            self.append(heap, ch.encode_utf8(&mut [0; 4]).as_bytes())?;
        }
        Ok(())
    }
}

pub(super) fn regex_bytes_substitute(
    context: (&mut Heap, ValueId),
    interner: &mut SymbolInterner,
    re: &PerlRegex,
    replacement_id: ByteReplacement,
    originals: &[r_core::intern::InternedStr],
    op: PrimitiveId,
    replacement_mode: BytesReplacementMode,
) -> Result<Vec<r_core::intern::InternedStr>, RSignal> {
    let (heap, caller) = context;
    let (replacement, _replacement) = byte_snapshot(heap, interner, replacement_id.id)?;
    let replacement_missing = replacement == b"\0NA";
    let mut out = Vec::with_capacity(originals.len());
    for (element, &original) in originals.iter().enumerate() {
        let (subject, _subject) = byte_snapshot(heap, interner, original)?;
        if subject == b"\0NA" {
            out.push(original);
            continue;
        }
        let (mapped, _mapped) = position_text(heap, interner, original, true)?;
        let mut index = None;
        let mut result = ReplacementOutput::default();
        let mut copied = 0usize;
        let mut cursor = 0usize;
        let mut last_end = None;
        let mut missing = false;
        while cursor <= mapped.len() {
            heap.check_numerical_limits()?;
            let Some(caps) = re.reported(&mapped, cursor, element, heap, interner, caller)? else {
                break;
            };
            let Some(m) = caps.get(0) else {
                break;
            };
            if Some(m.end()) != last_end {
                if replacement_missing {
                    missing = true;
                    break;
                }
                let offsets = match &index {
                    Some(offsets) => offsets,
                    None => index.insert(ByteOffsets::new(heap, &mapped, subject.len())?),
                };
                let start = offsets.position(m.start());
                result.append(heap, &subject[copied..start])?;
                match replacement_mode {
                    BytesReplacementMode::Perl => expand_perl_replacement_bytes(
                        heap,
                        &replacement,
                        &subject,
                        offsets,
                        &caps,
                        &mut result,
                    )?,
                    BytesReplacementMode::Tre => {
                        // GNU's byte-oriented ERE adjuster expands only
                        // numeric backreferences; every other escaped byte is
                        // copied verbatim and never enters PCRE's \U/\L case
                        // handling. Translate the fancy engine's UTF-8 byte
                        // offsets in the one-char-per-input-byte mapping back
                        // to subject byte positions.
                        // Only numeric references from 1 to 9 are accepted.
                        let captures: [Option<(usize, usize)>; 10] = std::array::from_fn(|group| {
                            if group >= caps.len() {
                                return None;
                            }
                            caps.get(group).map(|capture| {
                                (
                                    offsets.position(capture.start()),
                                    offsets.position(capture.end()),
                                )
                            })
                        });
                        expand_tre_replacement_bytes(
                            heap,
                            &replacement,
                            &subject,
                            &captures,
                            &mut result,
                        )?;
                    }
                    // fixed=TRUE substitution copies the replacement as a
                    // literal string; backslashes have no adjuster meaning.
                    BytesReplacementMode::Fixed => result.append(heap, &replacement)?,
                }
                copied = offsets.position(m.end());
                last_end = Some(m.end());
                if op == SUB_FN {
                    break;
                }
            }
            if m.start() != m.end() {
                cursor = m.end();
            } else if let Some(ch) = mapped[m.end()..].chars().next() {
                cursor = m.end() + ch.len_utf8();
            } else {
                break;
            }
        }
        result.append(heap, &subject[copied..])?;
        out.push(if missing {
            interner.intern_bytes(b"\0NA")
        } else if last_end.is_none() {
            original
        } else {
            result.store(heap, interner, replacement_id.mark)?
        });
    }
    Ok(out)
}

/// `gsub(pattern, replacement, x)` — every match replaced per element
/// exactly as GNU's global substitution; sub replaces only the first.
/// Translate POSIX character-class interiors for the fancy engine —
/// backslash literal inside classes exactly as TRE arranges, doubling
/// for the Rust regex syntax exactly as the translation arranges.
pub(super) fn translate_posix_classes(pattern: &str) -> String {
    let mut out = String::with_capacity(pattern.len() + 8);
    let mut in_class = false;
    let mut class_start = false;
    let mut chars = pattern.chars().peekable();
    while let Some(ch) = chars.next() {
        if in_class {
            if ch == '\\' {
                // POSIX: literal backslash inside classes — double it for
                // the Rust engine exactly as the translation arranges.
                out.push('\\');
                out.push('\\');
                class_start = false;
                continue;
            }
            // A literal '[' inside a POSIX bracket expression does not
            // begin a nested class. Keep the Rust parser from interpreting
            // it as one and losing submatch captures during substitution.
            if ch == '[' && !matches!(chars.peek(), Some(':' | '.' | '=')) {
                out.push('\\');
            }
            if ch == ']' && !class_start {
                in_class = false;
                out.push(ch);
                continue;
            }
            out.push(ch);
            if ch != '^' {
                class_start = false;
            }
        } else {
            if ch == '[' {
                in_class = true;
                class_start = true;
                out.push(ch);
                continue;
            }
            if ch == '\\' {
                out.push(ch);
                if let Some(next) = chars.next() {
                    out.push(next);
                }
                continue;
            }
            out.push(ch);
        }
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SubstitutionEncoding {
    Bytes,
    Native,
    Utf8,
    Wide,
}

pub(super) enum SubstitutionInput {
    Pattern,
    Replacement,
    Subject(usize),
}

impl SubstitutionEncoding {
    // Unlike grep, a failed translation in sub/gsub aborts the operation.
    // Pattern and replacement are checked before compilation. Subjects are
    // checked in order only after the regular expression compiled.
    pub(super) fn validate(
        self,
        heap: &mut Heap,
        names: &mut SymbolInterner,
        id: r_core::InternedStr,
        input: SubstitutionInput,
        env: ValueId,
    ) -> Result<(), RSignal> {
        if self == Self::Bytes {
            return Ok(());
        }
        let Some(substitute) = tre_wide_substitution(names, id, heap.io.native_encoding) else {
            return Ok(());
        };
        let reason = match self {
            Self::Wide => {
                translation_warning(heap, names, id, substitute, "' to a wide string", env)?;
                "invalid"
            }
            Self::Utf8 => {
                if matches!(substitute, WideSubstitution::Ascii) {
                    translation_warning(heap, names, id, substitute, "' to UTF-8", env)?;
                }
                "invalid UTF-8"
            }
            Self::Native => "invalid in this locale",
            Self::Bytes => return Ok(()),
        };
        let message = match input {
            SubstitutionInput::Pattern => format!("'pattern' is {reason}"),
            SubstitutionInput::Replacement => format!("'replacement' is {reason}"),
            SubstitutionInput::Subject(i) => format!("input string {} is {reason}", i + 1),
        };
        Err(EvalError::Condition(message).into())
    }
}
