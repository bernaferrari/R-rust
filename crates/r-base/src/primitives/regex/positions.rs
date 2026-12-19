use super::common::{STRING_ELEMENT_BYTES, result_attribute};
use super::grep::regex_subject_ids;
use super::gsub_bytes::regex_scalar_operand_id;
use super::*;

/// grep.c selects a single encoding for the pattern and the entire
/// subject vector. Never pass byte-marked strings through a lossy UTF-8
/// conversion. A mapped scalar represents exactly one original byte.
pub(super) struct PositionInputs {
    pub(super) _pattern_charge: WorkspaceCharge,
    pub(super) _subject_charge: WorkspaceCharge,
    pub(super) pattern: String,
    pub(super) subjects: Vec<r_core::intern::InternedStr>,
    pub(super) bytes: bool,
    pub(super) wide: bool,
    pub(super) label: Option<&'static str>,
}

// GNU grep rejects a failed wtransChar2 conversion with a diagnostic,
// whereas agrep uses wtransChar and matches its byte substitutions.
pub(super) enum WideSubstitution {
    Ascii,
    Utf8,
}

impl WideSubstitution {
    pub(super) fn render(self, raw: &[u8]) -> String {
        match self {
            Self::Ascii => {
                let mut out = String::new();
                strings::visit_ascii_as_utf8(raw, |piece| {
                    out.extend(piece.iter().copied().map(char::from));
                    true
                });
                out
            }
            Self::Utf8 => strings::utf8_byte_substitute(raw),
        }
    }
}

pub(super) fn tre_wide_substitution(
    names: &SymbolInterner,
    id: r_core::intern::InternedStr,
    native: r_core::locale::NativeEncoding,
) -> Option<WideSubstitution> {
    use r_core::{intern::EncMark, locale::NativeEncoding};
    match (names.enc_mark(id), native) {
        (EncMark::Unknown, NativeEncoding::Ascii) if !names.string_bytes(id).is_ascii() => {
            Some(WideSubstitution::Ascii)
        }
        (EncMark::Utf8, _) | (EncMark::Unknown, NativeEncoding::Utf8)
            if !names.string_is_valid_utf8(id) =>
        {
            Some(WideSubstitution::Utf8)
        }
        _ => None,
    }
}

pub(in crate::primitives) fn invalid_wide_input(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    id: r_core::intern::InternedStr,
    env: ValueId,
) -> Result<bool, RSignal> {
    let Some(substitute) = tre_wide_substitution(names, id, heap.io.native_encoding) else {
        return Ok(false);
    };
    translation_warning(heap, names, id, substitute, "' to a wide string", env)?;
    Ok(true)
}

// sysutils.c uses a 256-byte diagnostic buffer. Never render the entire
// failing subject just to display the prefix. The extra byte distinguishes
// exactly 255 bytes from a truncated message.
pub(super) fn translation_warning(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    id: r_core::InternedStr,
    substitute: WideSubstitution,
    target: &str,
    env: ValueId,
) -> Result<(), RSignal> {
    let raw = names.string_bytes(id);
    let mut buffer = [0u8; 256];
    let mut used = 0;
    let mut emit = |chunk: &[u8]| {
        let n = chunk.len().min(buffer.len() - used);
        buffer[used..used + n].copy_from_slice(&chunk[..n]);
        used += n;
        used < buffer.len()
    };
    match substitute {
        WideSubstitution::Ascii => strings::visit_ascii_as_utf8(raw, &mut emit),
        WideSubstitution::Utf8 => {
            for chunk in raw.utf8_chunks() {
                if heap.io.native_encoding == r_core::locale::NativeEncoding::Ascii {
                    // reEnc3 converts one unrepresentable wide code unit
                    // to a dot per byte of the source wchar_t.
                    for ch in chunk.valid().chars() {
                        let keep = if ch.is_ascii() {
                            emit(&[ch as u8])
                        } else {
                            emit(b"....")
                        };
                        if !keep {
                            break;
                        }
                    }
                } else if !emit(chunk.valid().as_bytes()) {
                    break;
                }
                strings::visit_ascii_as_utf8(chunk.invalid(), &mut emit);
                if !emit(&[]) {
                    break;
                }
            }
        }
    }
    let shown = if used == buffer.len() {
        let n = r_core::diagnostic::mbcs_truncate_tail_len(&buffer[..252]);
        buffer[n..n + 3].copy_from_slice(b"...");
        &buffer[..n + 3]
    } else {
        &buffer[..used]
    };
    let shown = std::str::from_utf8(shown)
        .map_err(|_| EvalError::TypeError("invalid translation diagnostic"))?;
    let warning =
        r_core::diagnostic::checked_message(heap, ["unable to translate '", shown, target])?;
    let _message = heap.reserve_diagnostic(warning.capacity())?;
    signal_warning(heap, names, &warning, env)
}

pub(in crate::primitives) fn position_text(
    heap: &mut Heap,
    names: &SymbolInterner,
    id: InternedStr,
    bytes: bool,
) -> Result<(String, WorkspaceCharge), EvalError> {
    let raw = names.string_bytes(id);
    if bytes {
        let len = raw
            .len()
            .saturating_add(raw.iter().filter(|b| !b.is_ascii()).count());
        let charge = heap.reserve_workspace(len)?;
        let mut text = String::new();
        text.try_reserve_exact(len)
            .map_err(|_| EvalError::TypeError("allocation is too large"))?;
        text.extend(raw.iter().copied().map(char::from));
        return Ok((text, charge));
    }
    if names.enc_mark(id) == r_core::intern::EncMark::Latin1 {
        // The Windows-1252 compatibility translation emits at most four
        // bytes per input byte, with geometric String growth.
        let peak = heap.reserve_workspace(raw.len().saturating_mul(12).max(8))?;
        let text = names.utf8_text(id).into_owned();
        drop(peak);
        let charge = heap.reserve_workspace(text.capacity())?;
        return Ok((text, charge));
    }
    let text = names.string_text(id);
    let charge = heap.reserve_workspace(text.len())?;
    Ok((text.to_owned(), charge))
}

pub(super) fn position_inputs(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    pattern: ValueId,
    subjects: ValueId,
    bytes: bool,
    tre: bool,
    env: ValueId,
) -> Result<PositionInputs, RSignal> {
    let pattern = regex_scalar_operand_id(heap, names, pattern, "pattern", env)?;
    if names.string_bytes(pattern) == b"\0NA" {
        return Err(EvalError::TypeError("invalid 'pattern' argument").into());
    }
    let ids = regex_subject_ids(heap, subjects);
    heap.check_allocation(ids.len(), size_of::<r_core::intern::InternedStr>())?;
    let mut all = std::iter::once(&pattern).chain(ids);
    let bytes = bytes
        || all
            .clone()
            .any(|&id| names.enc_mark(id) == r_core::intern::EncMark::Bytes);
    // An unmarked single-byte locale also uses byte-sized matching units.
    // Keep index.type and useBytes tied to the original input contract.
    let native = heap.io.native_encoding;
    let wide = tre
        && !bytes
        && (native == r_core::locale::NativeEncoding::Utf8
            || all.clone().any(|&id| {
                names.enc_mark(id) == r_core::intern::EncMark::Utf8
                    || (native != r_core::locale::NativeEncoding::Latin1
                        && names.enc_mark(id) == r_core::intern::EncMark::Latin1)
            }));
    let label = if bytes {
        Some("bytes")
    } else if all.all(|&id| names.string_bytes(id).is_ascii()) {
        Some("chars")
    } else {
        None
    };
    if wide && invalid_wide_input(heap, names, pattern, env)? {
        return Err(EvalError::TypeError("regular expression is invalid").into());
    }
    let bytes = bytes || tre && !wide;
    let (pattern, _pattern_charge) = position_text(heap, names, pattern, bytes)?;
    regex_workspace_guard(&pattern)?;
    let (subjects, _subject_charge) = subject_snapshot(heap, subjects)?;
    Ok(PositionInputs {
        pattern,
        subjects,
        _pattern_charge,
        _subject_charge,
        bytes,
        wide,
        label,
    })
}

#[derive(Default)]
pub(super) struct MatchRows {
    pub(super) positions: Vec<i32>,
    pub(super) lengths: Vec<i32>,
    pub(super) captures: Vec<(i32, i32)>,
    pub(super) position_charge: Option<r_core::heap::DiagnosticCharge>,
    pub(super) length_charge: Option<r_core::heap::DiagnosticCharge>,
    pub(super) capture_charge: Option<r_core::heap::DiagnosticCharge>,
}

/// Borrow each split field directly from the current subject. Only byte
/// mode needs scratch storage to reverse the one-byte-to-one-scalar map.
#[derive(Default)]
pub(in crate::primitives) struct SplitPieces {
    ids: Vec<InternedStr>,
    charge: Option<WorkspaceCharge>,
}

impl SplitPieces {
    pub(in crate::primitives) fn push(
        &mut self,
        heap: &mut Heap,
        names: &mut SymbolInterner,
        piece: &str,
        bytes: bool,
        mark: r_core::intern::EncMark,
    ) -> Result<(), EvalError> {
        if self.ids.len().is_multiple_of(512) {
            heap.check_numerical_limits()?;
        }
        let length = self.ids.len() + 1;
        MatchRows::grow(heap, &mut self.ids, &mut self.charge, length)?;
        let id = if bytes && !piece.is_ascii() {
            let (mut raw, _charge) = workspace_vec(heap, piece.chars().count())?;
            raw.extend(piece.chars().map(|c| c as u8));
            names.intern_bytes_marked_checked(heap, &raw, mark, 0)?
        } else {
            names.intern_bytes_marked_checked(heap, piece.as_bytes(), mark, 0)?
        };
        self.ids.push(id);
        Ok(())
    }

    pub(in crate::primitives) fn finish(
        self,
        heap: &mut Heap,
    ) -> Result<Vec<InternedStr>, EvalError> {
        drop(self.charge);
        heap.check_allocation(self.ids.len(), STRING_ELEMENT_BYTES)?;
        Ok(self.ids)
    }
}

impl MatchRows {
    // Admit the replacement alongside the old buffer. Keep each charge
    // until its vector is dropped or moves into the R heap.
    pub(super) fn grow<T>(
        heap: &mut Heap,
        buffer: &mut Vec<T>,
        charge: &mut Option<r_core::heap::DiagnosticCharge>,
        required: usize,
    ) -> Result<(), EvalError> {
        if required > buffer.capacity() {
            let capacity = required.max(buffer.capacity().saturating_mul(2));
            let ticket = heap.reserve_workspace(capacity.saturating_mul(size_of::<T>()))?;
            let mut next = Vec::new();
            next.try_reserve_exact(capacity)
                .map_err(|_| EvalError::TypeError("allocation is too large"))?;
            next.append(buffer);
            *buffer = next;
            *charge = Some(ticket);
        }
        Ok(())
    }

    pub(super) fn reserve(
        &mut self,
        heap: &mut Heap,
        count: usize,
        groups: usize,
    ) -> Result<(), EvalError> {
        let cells = count
            .checked_mul(groups)
            .ok_or(EvalError::TypeError("allocation is too large"))?;
        Self::grow(heap, &mut self.positions, &mut self.position_charge, count)?;
        Self::grow(heap, &mut self.lengths, &mut self.length_charge, count)?;
        Self::grow(heap, &mut self.captures, &mut self.capture_charge, cells)
    }

    pub(in crate::primitives) fn push(
        &mut self,
        heap: &mut Heap,
        position: i32,
        len: i32,
        groups: usize,
    ) -> Result<(), EvalError> {
        self.reserve(heap, self.positions.len() + 1, groups)?;
        self.positions.push(position);
        self.lengths.push(len);
        Ok(())
    }

    pub(super) fn into_value(
        self,
        heap: &mut Heap,
        interner: &mut SymbolInterner,
        group_names: &[&str],
        index_type: Option<&str>,
    ) -> EvalResult {
        let n = self.positions.len();
        drop(self.position_charge);
        let start = heap.alloc(RObject::Integer(self.positions));
        drop(self.length_charge);
        let len = heap.alloc(RObject::Integer(self.lengths));
        let mut result = result_attribute(heap, interner, start, "match.length", len)?;
        if let Some(label) = index_type {
            heap.check_allocation(1, STRING_ELEMENT_BYTES)?;
            let index = heap.alloc(RObject::String(vec![interner.intern_string(label)]));
            result = result_attribute(heap, interner, result, "index.type", index)?;
            heap.check_allocation(1, size_of::<i32>())?;
            let bytes = heap.alloc(RObject::Logical(vec![1]));
            result = result_attribute(heap, interner, result, "useBytes", bytes)?;
        }
        let g = group_names.len();
        if g > 0 {
            let charge = heap.reserve_workspace(g.saturating_mul(STRING_ELEMENT_BYTES))?;
            let mut ids = Vec::with_capacity(g);
            for name in group_names {
                ids.push(interner.intern_bytes_marked_checked(
                    heap,
                    name.as_bytes(),
                    r_core::intern::EncMark::Unknown,
                    0,
                )?);
            }
            drop(charge);
            let names = heap.alloc(RObject::String(ids));
            heap.check_allocation(2, size_of::<i32>() + size_of::<ValueId>())?;
            let dim = heap.alloc(RObject::Integer(vec![n as i32, g as i32]));
            let dimnames = heap.alloc(RObject::List(vec![ValueId::NIL, names]));
            for (which, name) in ["capture.start", "capture.length"].into_iter().enumerate() {
                // The row-major pairs stay live until both column-major
                // matrices have been published. The second overlaps the first.
                let cells = n
                    .checked_mul(g)
                    .ok_or(EvalError::TypeError("allocation is too large"))?;
                heap.check_allocation(cells, size_of::<i32>())?;
                let mut values = Vec::new();
                values
                    .try_reserve_exact(cells)
                    .map_err(|_| EvalError::TypeError("allocation is too large"))?;
                for col in 0..g {
                    for row in 0..n {
                        let (pos, len) = self.captures[row * g + col];
                        values.push(if which == 0 { pos } else { len });
                    }
                }
                let matrix = heap.alloc(RObject::Integer(values));
                let matrix = result_attribute(heap, interner, matrix, "dim", dim)?;
                let matrix = result_attribute(heap, interner, matrix, "dimnames", dimnames)?;
                result = result_attribute(heap, interner, result, name, matrix)?;
            }
            result = result_attribute(heap, interner, result, "capture.names", names)?;
        }
        Ok(result)
    }
}

/// grepRaw(pattern, x) — GNU's byte-oriented matching lattice exactly as
/// grep.c's do_grepraw arranges: the R-level wrapper's character coercion
/// (charToRaw through as.character) lands here directly, positions are
/// 1-based byte offsets, and the fixed lattice searches by hand exactly as
/// fgrepraw1 arranges since TRE's REG_LITERAL mishandles embedded NULs.
pub fn grep_raw_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's R-level wrapper re-matches every supplied argument by tag
    // exactly as its formals arrange — pattern, x, offset, ignore.case,
    // fixed, value, all, invert — the unsupplied positions riding their
    // defaults. The primitive receives the user's pairlist directly in
    // this port, so the same tag matching lands here positionally.
    let roots = heap.eval.eval_roots.frame();
    let mut operands = [ValueId::NIL; 8];
    let names = [
        "pattern",
        "x",
        "offset",
        "ignore.case",
        "fixed",
        "value",
        "all",
        "invert",
    ];
    let mut cursor = args;
    let mut positional = 0usize;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        if car == ValueId::MISSING {
            return Err(
                EvalError::Condition(format!("argument {} is empty", positional + 1)).into(),
            );
        }
        let evaluated = roots.protect(eval(heap, interner, car, caller_env)?);
        let forced = force_if_promise(heap, interner, evaluated)?;
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name)),
            _ => None,
        };
        let slot = match tag_name {
            Some(tagged) => names.iter().position(|n| *n == tagged),
            None => {
                let pos = positional;
                positional += 1;
                (pos < 8).then_some(pos)
            }
        };
        if let Some(idx) = slot {
            operands[idx] = roots.protect(forced);
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    fn bytes<'a>(heap: &'a Heap, interner: &'a SymbolInterner, v: ValueId) -> Option<&'a [u8]> {
        match heap.object(v) {
            Some(RObject::Raw(raw)) => Some(raw),
            Some(RObject::String(ids)) => Some(interner.string_text(*ids.first()?).as_bytes()),
            _ => None,
        }
    }
    let mut snapshot = |v, error| -> Result<_, EvalError> {
        let length = bytes(heap, interner, v)
            .ok_or(EvalError::TypeError(error))?
            .len();
        let (mut raw, charge) = workspace_vec(heap, length)?;
        raw.extend_from_slice(bytes(heap, interner, v).ok_or(EvalError::TypeError(error))?);
        Ok((raw, charge))
    };
    let (pattern, _pattern_charge) = snapshot(operands[0], "invalid 'pattern' argument")?;
    let (text, _text_charge) = snapshot(operands[1], "invalid 'text' argument")?;
    let int_scalar = |heap: &Heap, v: ValueId| -> i64 {
        match heap.object(v) {
            Some(RObject::Integer(vals)) if !vals.is_empty() => vals[0] as i64,
            Some(RObject::Real(vals)) if !vals.is_empty() => vals[0] as i64,
            Some(RObject::Logical(vals)) if !vals.is_empty() => vals[0] as i64,
            _ => 1,
        }
    };
    let bool_scalar = |heap: &Heap, v: ValueId, default: bool| -> bool {
        match heap.object(v) {
            Some(RObject::Logical(vals)) if !vals.is_empty() => {
                vals[0] != 0 && vals[0] != r_core::object::NA_INTEGER
            }
            _ => default,
        }
    };
    let offset = int_scalar(heap, operands[2]);
    let ignore_case = bool_scalar(heap, operands[3], false);
    let fixed = bool_scalar(heap, operands[4], false);
    let value = bool_scalar(heap, operands[5], false);
    let all = bool_scalar(heap, operands[6], false);
    let invert = bool_scalar(heap, operands[7], false);

    // GNU's argument-ordering warnings exactly as do_grepraw arranges —
    // fixed matching never consults case folding, and position inversion
    // only composes with value extraction.
    if fixed && ignore_case {
        signal_warning(
            heap,
            interner,
            "argument 'ignore.case = TRUE' will be ignored",
            caller_env,
        )?;
    }
    let invert = if invert && !value {
        signal_warning(
            heap,
            interner,
            "argument 'invert = TRUE' will be ignored",
            caller_env,
        )?;
        false
    } else {
        invert
    };

    if offset < 1 {
        return Err(EvalError::TypeError("invalid 'offset' argument").into());
    }
    if offset as usize > text.len() {
        return Ok(heap.alloc(RObject::Integer(Vec::new())));
    }
    if fixed && pattern.is_empty() {
        return Ok(heap.alloc(match (value, all) {
            (true, true) => RObject::List(Vec::new()),
            (true, false) => RObject::Raw(Vec::new()),
            _ => RObject::Integer(Vec::new()),
        }));
    }
    let regex = if fixed {
        None
    } else {
        let len = pattern
            .len()
            .saturating_add(pattern.iter().filter(|b| !b.is_ascii()).count());
        let _wide_pattern = heap.reserve_workspace(len)?;
        let mut source = String::new();
        source
            .try_reserve_exact(len)
            .map_err(|_| EvalError::TypeError("allocation is too large"))?;
        source.extend(pattern.iter().copied().map(char::from));
        validate_tre_pattern(heap, interner, &source, caller_env)?;
        let re = r_core::regex::SessionPattern::search_with_case(heap, &source, ignore_case)?;
        let (mut chars, charge) = workspace_vec(heap, text.len())?;
        chars.extend(text.iter().copied().map(char::from));
        Some((re, chars, charge))
    };

    // Raw data maps one byte to one search unit. Only value extraction
    // needs end offsets. Position-only searches retain the final vector.
    let mut starts = Vec::new();
    let mut spans = Vec::new();
    let mut charge = None;
    let mut cursor = offset as usize - 1;
    while cursor <= text.len() {
        if (starts.len() + spans.len()).is_multiple_of(512) {
            heap.check_numerical_limits()?;
        }
        let found = if let Some((re, chars, _)) = &regex {
            re.find(chars, cursor)
        } else {
            while pattern.len() <= text.len() - cursor && !text[cursor..].starts_with(&pattern) {
                cursor += 1;
                if cursor.is_multiple_of(4096) {
                    heap.check_numerical_limits()?;
                }
            }
            (pattern.len() <= text.len() - cursor).then(|| (cursor, cursor + pattern.len()))
        };
        let Some((start, end)) = found else { break };
        if value {
            let count = spans.len() + 1;
            MatchRows::grow(heap, &mut spans, &mut charge, count)?;
            spans.push((start, end));
        } else {
            let count = starts.len() + 1;
            MatchRows::grow(heap, &mut starts, &mut charge, count)?;
            starts.push(
                i32::try_from(start + 1)
                    .map_err(|_| EvalError::TypeError("long vectors not supported yet"))?,
            );
        }
        if !all {
            break;
        }
        cursor = if end == start { start + 1 } else { end };
    }
    drop(regex);
    if !value {
        drop(charge);
        return Ok(heap.alloc(RObject::Integer(starts)));
    }

    fn raw_result(heap: &mut Heap, first: &[u8], second: &[u8]) -> EvalResult {
        let (mut bytes, charge) = workspace_vec(heap, first.len().saturating_add(second.len()))?;
        bytes.extend_from_slice(first);
        bytes.extend_from_slice(second);
        drop(charge);
        Ok(heap.alloc(RObject::Raw(bytes)))
    }

    // With no matches the fixed inverse is the original raw vector,
    // while the ERE inverse with all=TRUE wraps it in a one-item list.
    if !all || (fixed && invert && spans.is_empty()) {
        return match spans.first() {
            Some(&(start, end)) if end > start => {
                if invert {
                    raw_result(heap, &text[..start], &text[end..])
                } else {
                    raw_result(heap, &text[start..end], &[])
                }
            }
            _ if invert => raw_result(heap, &text, &[]),
            _ => Ok(heap.alloc(RObject::Raw(Vec::new()))),
        };
    }
    let count = spans.len() + usize::from(invert);
    if heap
        .limits
        .node_cap
        .is_some_and(|cap| count.saturating_add(1) > cap.saturating_sub(heap.live_count()))
    {
        return Err(EvalError::TypeError("arena node limit exceeded").into());
    }
    let (mut items, items_charge) = workspace_vec(heap, count)?;
    // The spans do not overlap. Preflight the whole result before
    // publishing any raw pieces into the arena.
    let matched: usize = spans.iter().map(|&(start, end)| end - start).sum();
    heap.check_allocation(
        if invert {
            text.len() - matched
        } else {
            matched
        },
        1,
    )?;
    let mut previous = 0;
    for (index, (start, end)) in spans.into_iter().enumerate() {
        if index.is_multiple_of(512) {
            heap.check_numerical_limits()?;
        }
        let piece = if invert {
            &text[previous..start]
        } else {
            &text[start..end]
        };
        items.push(raw_result(heap, piece, &[])?);
        previous = end;
    }
    if invert {
        items.push(raw_result(heap, &text[previous..], &[])?);
    }
    drop(items_charge);
    Ok(heap.alloc(RObject::List(items)))
}
