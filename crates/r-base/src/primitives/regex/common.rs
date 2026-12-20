use super::grep::regex_subject_ids;
use super::*;

// heap::payload_estimate counts R string elements as eight bytes, even
// when their temporary InternedStr IDs occupy four. Admission must cover
// the published payload before crossing the allocation boundary.
pub(in crate::primitives) const STRING_ELEMENT_BYTES: usize = 8;

/// The owner stays live across nested calls and GC. At publication the
/// caller drops the ticket immediately before transferring the Vec to R.
pub(in crate::primitives) fn workspace_vec<T>(
    heap: &mut Heap,
    count: usize,
) -> Result<(Vec<T>, WorkspaceCharge), EvalError> {
    let charge = heap.reserve_workspace(count.saturating_mul(size_of::<T>()))?;
    let mut values = Vec::new();
    values
        .try_reserve_exact(count)
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    Ok((values, charge))
}

pub(in crate::primitives) fn subject_snapshot(
    heap: &mut Heap,
    x: ValueId,
) -> Result<(Vec<InternedStr>, WorkspaceCharge), EvalError> {
    let (mut values, charge) = workspace_vec(heap, regex_subject_ids(heap, x).len())?;
    values.extend_from_slice(regex_subject_ids(heap, x));
    Ok((values, charge))
}

pub(in crate::primitives) fn wide_chars(
    heap: &mut Heap,
    text: &str,
) -> Result<(Vec<char>, WorkspaceCharge), EvalError> {
    let (mut values, charge) = workspace_vec(heap, text.chars().count())?;
    values.extend(text.chars());
    Ok((values, charge))
}

/// This attribute helper copies the vector payload. Account for the
/// complete old and new payloads before cloning either result type.
pub(super) fn result_attribute(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    target: ValueId,
    name: &str,
    value: ValueId,
) -> Result<ValueId, EvalError> {
    match heap.object(target) {
        Some(body @ (RObject::Integer(_) | RObject::String(_))) => {
            heap.check_allocation(r_core::heap::payload_estimate(body), 1)?
        }
        _ => return Err(EvalError::TypeError("invalid regex result")),
    }
    copy_with_attrib(heap, interner, target, name, value)
}

/// GNU grep.c's `reg_report` arrangement: TRE compile failures first
/// signal the compilation warning and then raise the invalid-regexp error
/// with the same `tre_regerror` reason text. Letting the warning machinery
/// run here is semantically important — options(warn=2) converts this to
/// the warning-derived error before the invalid-regexp error can fire.
pub(super) fn report_tre_compile_error(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    pattern: &str,
    error: r_core::regex::PosixRegexError,
    caller_env: ValueId,
) -> RSignal {
    let reason = error.reason();
    let warning = format!("TRE pattern compilation error '{reason}'");
    if let Err(signal) = signal_warning(heap, interner, &warning, caller_env) {
        return signal;
    }
    EvalError::Condition(format!(
        "invalid regular expression '{pattern}', reason '{reason}'"
    ))
    .into()
}

pub(in crate::primitives) fn validate_tre_pattern(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    pattern: &str,
    caller_env: ValueId,
) -> Result<(), RSignal> {
    match r_core::regex::SessionPattern::validate(heap, pattern)? {
        Ok(_) => Ok(()),
        Err(error) => Err(report_tre_compile_error(
            heap, interner, pattern, error, caller_env,
        )),
    }
}
