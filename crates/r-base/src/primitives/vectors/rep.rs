use super::*;

/// Reuse a single repetition pattern for the data and names. A length
/// override takes precedence over times, so a short prefix never has to
/// construct the full repeated vector.
struct Repetition {
    len: usize,
    each: usize,
    counts: Option<Vec<usize>>,
}

impl Repetition {
    /// Matches GNU R's 64-bit `R_XLEN_T_MAX` (`2^52`) so `rep()` reports
    /// PR#18926 overflow errors before attempting an impossible allocation.
    /// Typed as `u64` so 32-bit targets such as `wasm32` compile cleanly.
    const R_XLEN_T_MAX: u64 = 1u64 << 52;

    fn regular(n: usize, times: usize, each: usize) -> Result<Self, RSignal> {
        let len = n
            .checked_mul(each)
            .and_then(|m| m.checked_mul(times))
            .filter(|&len| (len as u64) <= Self::R_XLEN_T_MAX)
            .ok_or(EvalError::TypeError(
                "length(x) * 'times' * 'each' is too large",
            ))?;
        Ok(Self {
            len,
            each,
            counts: None,
        })
    }

    fn scheduled(n: usize, times: &[usize], each: usize) -> Result<Self, RSignal> {
        if n.checked_mul(each) != Some(times.len()) {
            return Err(EvalError::TypeError(if each == 1 {
                "invalid 'times' argument"
            } else {
                "invalid 'times' argument, given the value of 'each'"
            })
            .into());
        }
        if each == 0 {
            return Self::regular(n, 0, 0);
        }
        let len = times
            .iter()
            .try_fold(0usize, |acc, &v| acc.checked_add(v))
            .ok_or(EvalError::TypeError("allocation is too large"))?;
        let counts = times
            .chunks_exact(each)
            .map(|chunk| chunk.iter().sum())
            .collect();
        Ok(Self {
            len,
            each,
            counts: Some(counts),
        })
    }

    fn expand<T: Copy>(&self, heap: &Heap, values: &[T]) -> Result<Vec<T>, RSignal> {
        if self.len > 0 && (values.is_empty() || self.each == 0) {
            return Err(EvalError::TypeError("invalid 'each' argument").into());
        }
        let counts_bytes = self.counts.as_ref().map_or(0, |counts| {
            counts.capacity().saturating_mul(size_of::<usize>())
        });
        let bytes = self
            .len
            .checked_mul(size_of::<T>())
            .and_then(|bytes| bytes.checked_add(counts_bytes))
            .ok_or(EvalError::TypeError("allocation is too large"))?;
        heap.check_allocation(bytes, 1)?;
        heap.check_numerical_limits()?;
        let mut out = Vec::new();
        out.try_reserve_exact(self.len)
            .map_err(|_| EvalError::TypeError("allocation is too large"))?;
        if self.len == 0 {
            return Ok(out);
        }
        const BATCH: usize = 8192;
        if let Some(counts) = &self.counts {
            if counts.len() != values.len() {
                return Err(EvalError::TypeError("invalid 'times' argument").into());
            }
            for (i, (value, count)) in values.iter().zip(counts).enumerate() {
                if i.is_multiple_of(BATCH) {
                    heap.check_numerical_limits()?;
                }
                let mut remaining = *count;
                while remaining > BATCH {
                    heap.check_numerical_limits()?;
                    out.extend(std::iter::repeat_n(*value, BATCH));
                    remaining -= BATCH;
                }
                out.extend(std::iter::repeat_n(*value, remaining));
            }
        } else {
            for start in (0..self.len).step_by(BATCH) {
                heap.check_numerical_limits()?;
                let end = self.len.min(start.saturating_add(BATCH));
                out.extend((start..end).map(|i| values[(i / self.each) % values.len()]));
            }
        }
        Ok(out)
    }

    fn apply(&self, heap: &mut Heap, source: ValueId) -> EvalResult {
        let result = match heap.object(source) {
            Some(RObject::Integer(x)) => RObject::Integer(self.expand(heap, x)?),
            Some(RObject::Logical(x)) => RObject::Logical(self.expand(heap, x)?),
            Some(RObject::Real(x)) => RObject::Real(self.expand(heap, x)?),
            Some(RObject::Complex(x)) => RObject::Complex(self.expand(heap, x)?),
            Some(RObject::Raw(x)) => RObject::Raw(self.expand(heap, x)?),
            Some(RObject::String(x)) => RObject::String(self.expand(heap, x)?),
            Some(RObject::List(x)) => RObject::List(self.expand(heap, x)?),
            Some(RObject::Expression(x)) => RObject::Expression(self.expand(heap, x)?),
            _ => return Err(replication_error(heap, source)),
        };
        Ok(heap.alloc(result))
    }
}

pub fn rep_primitive(heap: &mut Heap, source: ValueId, times: ValueId) -> EvalResult {
    let count = first_real(heap, times)?.trunc();
    if !count.is_finite() || count < 0.0 {
        return Err(EvalError::TypeError("invalid 'times' argument").into());
    }
    rep_each(heap, source, count as usize, 1)
}

pub fn rep_each(heap: &mut Heap, source: ValueId, times: usize, each: usize) -> EvalResult {
    Repetition::regular(storage_length(heap, source)?, times, each)?.apply(heap, source)
}

pub fn rep_per_element(
    heap: &mut Heap,
    source: ValueId,
    schedule: &[usize],
    each: usize,
) -> EvalResult {
    Repetition::scheduled(storage_length(heap, source)?, schedule, each)?.apply(heap, source)
}

pub fn rep_dispatch(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let probe = dispatch_or_eval_probe(heap, interner, "rep", args, caller_env)?;
    if let Some(value) = probe.dispatched {
        return Ok(value);
    }
    rep_dispatch_inner(heap, interner, probe.promised_args, caller_env)
}

fn repetition_count(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: Option<ValueId>,
    caller_env: ValueId,
    argument: &str,
) -> Result<Option<usize>, RSignal> {
    let Some(value) = value else {
        return Ok(None);
    };
    let n = vector_length(heap, value).unwrap_or(0);
    if n != 1 {
        conditions::signal_warning_with_call(
            heap,
            interner,
            &format!("first element used of '{argument}' argument"),
            caller_env,
            heap.eval.primitive_call,
        )?;
    }
    if n == 0 {
        return Ok(None);
    }
    let raw = match heap.object(value) {
        Some(RObject::Integer(x) | RObject::Logical(x)) => f64::from(x[0]),
        Some(RObject::Real(x)) => x[0],
        _ => {
            let x = coercion::coerce_integer(heap, interner, value, caller_env)?;
            f64::from(coercion::first_as_integer(heap, x))
        }
    }
    .trunc();
    if !raw.is_finite()
        || raw <= f64::from(i32::MIN)
        || (argument == "each" && raw > Repetition::R_XLEN_T_MAX as f64)
    {
        return Ok(None);
    }
    if raw < 0.0 {
        return Err(EvalError::Condition(format!("invalid '{argument}' argument")).into());
    }
    Ok(Some(raw as usize))
}

fn repetition_type(heap: &Heap, source: ValueId) -> &'static str {
    match heap.object(source) {
        _ if source == ValueId::MISSING => "symbol",
        Some(RObject::Primitive(id)) if id.is_special() => "special",
        _ => r_core::prim::type_name(heap, source),
    }
}

fn replication_error(heap: &Heap, source: ValueId) -> RSignal {
    let kind = repetition_type(heap, source);
    EvalError::Condition(format!("attempt to replicate an object of type '{kind}'")).into()
}

fn repetition_vector(heap: &Heap, source: ValueId) -> bool {
    matches!(
        heap.object(source),
        Some(
            RObject::Integer(_)
                | RObject::Logical(_)
                | RObject::Real(_)
                | RObject::Complex(_)
                | RObject::String(_)
                | RObject::Raw(_)
                | RObject::List(_)
                | RObject::Expression(_)
                | RObject::Altrep(_)
        )
    )
}

pub fn rep_dispatch_inner(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // The dispatch operand is evaluated before matching. An empty first
    // operand is distinct from leaving x unspecified in a named call.
    if args == ValueId::NIL {
        return Ok(ValueId::NIL);
    }
    if matches!(heap.object(args), Some(RObject::Pairlist { car, .. }) if *car == ValueId::MISSING)
    {
        return Err(r_core::eval::unnamed_missing_argument(
            heap, interner, caller_env,
        ));
    }
    let roots = heap.eval.eval_roots.frame();
    roots.protect(args);
    roots.protect(caller_env);
    let mut slots = r_core::prim::match_raw_args(
        heap,
        interner,
        args,
        &["x", "times", "length.out", "each", "..."],
    )?;
    // Evaluate in call order, retaining each value through any following
    // promise, active binding, warning handler or collection.
    let mut cursor = args;
    while let Some((car, cdr, _)) = pairlist_parts(heap, cursor) {
        if car != ValueId::MISSING {
            let evaluated = eval(heap, interner, car, caller_env)?;
            let value = roots.protect(force_if_promise(heap, interner, evaluated)?);
            for slot in &mut slots {
                if *slot == Some(car) {
                    *slot = Some(value);
                }
            }
        }
        cursor = cdr;
    }
    let arg = |i: usize| slots[i].filter(|&v| v != ValueId::MISSING);
    let source = arg(0).unwrap_or(ValueId::MISSING);
    if matches!(heap.object(source), Some(RObject::Pairlist { .. })) {
        return Err(EvalError::TypeError("replication of pairlists is defunct").into());
    }
    let length_arg = match arg(2) {
        Some(v) => Some(roots.protect(materialize_operand(heap, v)?)),
        None => None,
    };
    let each_arg = match arg(3) {
        Some(v) => Some(roots.protect(materialize_operand(heap, v)?)),
        None => None,
    };
    let length = repetition_count(heap, interner, length_arg, caller_env, "length.out")?;
    let each = repetition_count(heap, interner, each_arg, caller_env, "each")?.unwrap_or(1);
    if source == ValueId::NIL {
        if length.unwrap_or(0) > 0 {
            conditions::signal_warning_with_call(
                heap,
                interner,
                "'x' is NULL so the result will be NULL",
                caller_env,
                heap.eval.primitive_call,
            )?;
        }
        return Ok(source);
    }
    // GNU checks length.out and each before rejecting non-vectors.
    // A zero-length environment follows the ordinary empty-input path.
    if !repetition_vector(heap, source) {
        if (source == ValueId::EMPTY_ENV
            || matches!(heap.object(source), Some(RObject::Environment { .. })))
            && storage_length(heap, source)? == 0
        {
            return if length.unwrap_or(0) == 0 {
                Ok(source)
            } else {
                Err(EvalError::TypeError("cannot set length of non-(vector or list)").into())
            };
        }
        return Err(replication_error(heap, source));
    }
    let n = storage_length(heap, source)?;
    if n == 0 {
        let len = length.unwrap_or(0);
        heap.check_allocation(
            len,
            match heap.object(source) {
                Some(RObject::Complex(_)) => 16,
                Some(RObject::Integer(_) | RObject::Logical(_)) => 4,
                Some(RObject::Raw(_)) => 1,
                _ => 8,
            },
        )?;
        return resize_vector(heap, interner, source, len);
    }
    let pattern = if let Some(len) = length {
        Repetition {
            len,
            each,
            counts: None,
        }
    } else if let Some(times) = arg(1) {
        let size = vector_length(heap, times).unwrap_or(0);
        if size != 1 {
            if size == 0 && each != 0 {
                return Err(EvalError::TypeError("invalid 'times' argument").into());
            }
            if n.checked_mul(each) != Some(size) {
                return Err(EvalError::TypeError(if each == 1 {
                    "invalid 'times' argument"
                } else {
                    "invalid 'times' argument, given the value of 'each'"
                })
                .into());
            }
        }
        let times = roots.protect(materialize_operand(heap, times)?);
        let times = if matches!(
            heap.object(times),
            Some(RObject::Integer(_) | RObject::Logical(_) | RObject::Real(_))
        ) {
            times
        } else {
            roots.protect(coercion::coerce_integer(heap, interner, times, caller_env)?)
        };
        let invalid = EvalError::TypeError("invalid 'times' argument");
        let count = |x: f64| {
            let x = x.trunc();
            if x.is_finite() && x >= 0.0 {
                Ok(x as usize)
            } else {
                Err(EvalError::TypeError("invalid 'times' argument"))
            }
        };
        if vector_length(heap, times) == Some(1) {
            Repetition::regular(n, count(first_real(heap, times)?)?, each)?
        } else {
            let size = vector_length(heap, times).unwrap_or(0);
            if size == 0 && each != 0 {
                return Err(invalid.into());
            }
            if n.checked_mul(each) != Some(size) {
                return Err(EvalError::TypeError(if each == 1 {
                    "invalid 'times' argument"
                } else {
                    "invalid 'times' argument, given the value of 'each'"
                })
                .into());
            }
            heap.check_allocation(size, size_of::<usize>() * 2)?;
            let schedule = match heap.object(times) {
                Some(RObject::Integer(v) | RObject::Logical(v)) => v
                    .iter()
                    .map(|&x| count(f64::from(x)))
                    .collect::<Result<Vec<_>, _>>()?,
                Some(RObject::Real(v)) => v
                    .iter()
                    .copied()
                    .map(count)
                    .collect::<Result<Vec<_>, _>>()?,
                _ => return Err(invalid.into()),
            };
            Repetition::scheduled(n, &schedule, each)?
        }
    } else {
        Repetition::regular(n, 1, each)?
    };
    let source = roots.protect(materialize_operand(heap, source)?);
    let mut result = roots.protect(pattern.apply(heap, source)?);
    if let Some(names) = get_attrib(heap, interner, source, "names") {
        let names = roots.protect(materialize_operand(heap, names)?);
        let repeated = roots.protect(pattern.apply(heap, names)?);
        result = roots.protect(copy_with_attrib(heap, interner, result, "names", repeated)?);
    }
    copy_rep_class(heap, interner, source, result)
}

pub fn finish_rep_classed(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    result: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    roots.protect(result);
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    copy_rep_class(heap, interner, operands[0], result)
}

fn copy_rep_class(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    source: ValueId,
    result: ValueId,
) -> EvalResult {
    // GNU's rep methods for datetime classes keep the chain — class and
    // tzone replicate across the repeated payload exactly.

    if is_posixct_classed(heap, interner, source) && !is_posixct_classed(heap, interner, result) {
        let tz = get_attrib(heap, interner, source, "tzone");
        let class = heap.alloc(RObject::String(vec![
            interner.intern_string("POSIXct"),
            interner.intern_string("POSIXt"),
        ]));
        let stamped =
            copy_with_attrib(heap, interner, result, "class", class).map_err(RSignal::from)?;
        return if let Some(tzv) = tz {
            copy_with_attrib(heap, interner, stamped, "tzone", tzv).map_err(RSignal::from)
        } else {
            Ok(stamped)
        };
    }
    if is_date_classed(heap, interner, source)
        && !is_posixct_classed(heap, interner, source)
        && !is_date_classed(heap, interner, result)
    {
        let class = heap.alloc(RObject::String(vec![interner.intern_string("Date")]));
        return copy_with_attrib(heap, interner, result, "class", class).map_err(RSignal::from);
    }
    Ok(result)
}

/// rep.int(x, times) — pairwise element recycling with names dropped
/// exactly as GNU's internal repetition (unlike rep, which preserves them).
pub fn rep_int_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    roots.protect(args);
    roots.protect(caller_env);
    let operands = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, 2, &roots)?;
    let source = operands[0];
    let times = operands[1];
    let factor = is_factor(heap, interner, source);
    if source == ValueId::MISSING {
        return Err(r_core::eval::unnamed_missing_argument(
            heap, interner, caller_env,
        ));
    }
    if get_attrib(heap, interner, source, "class").is_some() {
        // GNU do_rep_int gives the strict operands to rep.int first and
        // rep second. Methods can inspect these values with substitute().
        // Keep both promises forced across the probes. In particular,
        // quoted code supplied as data must not run during S3 lookup.
        let mut promised = ValueId::NIL;
        let (_, rest, first_tag) =
            pairlist_parts(heap, args).ok_or(EvalError::TypeError("invalid rep.int call"))?;
        let (_, _, second_tag) =
            pairlist_parts(heap, rest).ok_or(EvalError::TypeError("invalid rep.int call"))?;
        for (value, tag) in [(times, second_tag), (source, first_tag)] {
            let car = roots.protect(heap.alloc(RObject::Promise {
                expr: value,
                env: caller_env,
                value,
            }));
            promised = roots.protect(heap.alloc(RObject::Pairlist {
                car,
                tag,
                cdr: promised,
            }));
        }
        if let Some(result) = dispatch::probe_internal_methods(
            heap, interner, "rep.int", promised, caller_env, REP_INT,
        )?
        .dispatched
        {
            return Ok(result);
        }
        // The internal factor default drops names and retains levels.
        if !factor
            && let Some(result) = dispatch::probe_internal_methods(
                heap, interner, "rep", promised, caller_env, REP_INT,
            )?
            .dispatched
        {
            return Ok(result);
        }
    }
    let result = roots.protect(rep_int_inner(heap, interner, source, times, caller_env)?);
    if !factor {
        return copy_rep_class(heap, interner, source, result);
    }
    let ordered = matches!(
        get_attrib(heap, interner, source, "class"),
        Some(id) if matches!(
            heap.object(id),
            Some(RObject::String(vals)) if vals.iter().any(|v| interner.string_text(*v) == "ordered")
        )
    );
    let interned: Vec<r_core::intern::InternedStr> = if ordered {
        vec![
            interner.intern_string("ordered"),
            interner.intern_string("factor"),
        ]
    } else {
        vec![interner.intern_string("factor")]
    };
    let class_obj = heap.alloc(RObject::String(interned));
    let stamped =
        copy_with_attrib(heap, interner, result, "class", class_obj).map_err(RSignal::from)?;
    if let Some(levels) = get_attrib(heap, interner, source, "levels") {
        let stamped =
            copy_with_attrib(heap, interner, stamped, "levels", levels).map_err(RSignal::from)?;
        return Ok(stamped);
    }
    Ok(stamped)
}

fn rep_int_inner(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    source: ValueId,
    times: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let invalid = EvalError::TypeError("invalid 'times' value");
    if !repetition_vector(heap, times) {
        let kind = repetition_type(heap, times);
        return Err(EvalError::Condition(format!(
            "invalid type ({kind}) for 'times' (must be a vector)"
        ))
        .into());
    }
    if source != ValueId::NIL && !repetition_vector(heap, source) {
        return Err(replication_error(heap, source));
    }
    let n = storage_length(heap, source)?;
    let size = storage_length(heap, times)?;
    let scheduled = n == size;
    if !scheduled && size != 1 {
        return Err(invalid.into());
    }
    // The scalar case uses asReal; a schedule is coerced as a vector.
    let roots = heap.eval.eval_roots.frame();
    let counts = match heap.object(times) {
        Some(RObject::Integer(_) | RObject::Logical(_) | RObject::Real(_)) => times,
        Some(RObject::Raw(_)) if !scheduled => {
            return Err(EvalError::TypeError("unimplemented type 'raw' in 'asReal'\n").into());
        }
        Some(RObject::Expression(_) | RObject::List(_)) if !scheduled => return Err(invalid.into()),
        _ => {
            heap.check_allocation(size, size_of::<f64>())?;
            roots.protect(coercion::coerce_double(
                heap,
                interner,
                times,
                Some(caller_env),
            )?)
        }
    };
    let count = |i: usize| -> Result<usize, EvalError> {
        let raw = match heap.object(counts) {
            Some(RObject::Integer(v) | RObject::Logical(v)) => v.get(i).copied().map(f64::from),
            Some(RObject::Real(v)) => v.get(i).copied(),
            _ => None,
        }
        .ok_or(EvalError::TypeError("invalid 'times' value"))?
        .trunc();
        if !(0.0..=4_503_599_627_370_496.0).contains(&raw) {
            return Err(EvalError::TypeError("invalid 'times' value"));
        }
        if raw > usize::MAX as f64 {
            return Err(EvalError::TypeError("allocation is too large"));
        }
        Ok(raw as usize)
    };
    let pattern = if scheduled {
        heap.check_allocation(size, size_of::<usize>())?;
        let mut schedule = Vec::new();
        schedule
            .try_reserve_exact(size)
            .map_err(|_| EvalError::TypeError("allocation is too large"))?;
        let mut len = 0usize;
        for i in 0..size {
            if i.is_multiple_of(8192) {
                heap.check_numerical_limits()?;
            }
            let repeat = count(i)?;
            len = len
                .checked_add(repeat)
                .ok_or(EvalError::TypeError("allocation is too large"))?;
            schedule.push(repeat);
        }
        Repetition {
            len,
            each: 1,
            counts: Some(schedule),
        }
    } else {
        Repetition::regular(n, count(0)?, 1)?
    };
    if source == ValueId::NIL {
        return Err(EvalError::TypeError(if scheduled {
            "unimplemented type 'NULL' in 'rep2'\n"
        } else {
            "unimplemented type 'NULL' in 'rep3'\n"
        })
        .into());
    }
    pattern.apply(heap, source)
}

/// rep_len(x, length.out) — recycle or pad to the exact output length;
/// empty input fills the typed NA exactly as GNU.
pub fn rep_len_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    // GNU's admission discipline exactly: length.out is a scalar —
    // multi-element or empty input is invalid outright — NA, non-finite
    // and negative-integer values are invalid, while a fractional
    // negative truncates toward zero first (rep_len(1L, -0.5) is
    // length zero, not an error).
    let raw_len: f64 = match heap.object(operands[1]) {
        Some(RObject::Integer(vals)) | Some(RObject::Logical(vals)) => {
            if vals.len() != 1 {
                return Err(EvalError::Condition("invalid 'length.out' value".to_string()).into());
            }
            if vals[0] == r_core::object::NA_INTEGER {
                return Err(EvalError::Condition("invalid 'length.out' value".to_string()).into());
            }
            f64::from(vals[0])
        }
        Some(RObject::Real(vals)) => {
            if vals.len() != 1 {
                return Err(EvalError::Condition("invalid 'length.out' value".to_string()).into());
            }
            vals[0]
        }
        _ => return Err(EvalError::Condition("invalid 'length.out' value".to_string()).into()),
    };
    if raw_len.is_nan() || raw_len.is_infinite() {
        return Err(EvalError::Condition("invalid 'length.out' value".to_string()).into());
    }
    let truncated = raw_len.trunc();
    if truncated < 0.0 {
        return Err(EvalError::Condition("invalid 'length.out' value".to_string()).into());
    }
    let target = truncated as usize;
    // Pre-allocation admission — a target whose payload blows the host's
    // memory cap answers the memory-limit error instead of committing
    // the allocation, and anything past the Vec capacity ceiling is an
    // error rather than a raw-vec panic.
    let element_bytes = match heap.object(operands[0]) {
        Some(RObject::Complex(_)) => 16,
        Some(RObject::Integer(_) | RObject::Logical(_)) => 4,
        Some(RObject::Raw(_)) => 1,
        _ => 8,
    };
    heap.check_allocation(target, element_bytes)?;
    let value = operands[0];
    match heap.object(value).cloned() {
        Some(RObject::Integer(vals)) => {
            if vals.is_empty() {
                return Ok(heap.alloc(RObject::Integer(vec![r_core::object::NA_INTEGER; target])));
            }
            let out: Vec<i32> = (0..target).map(|i| vals[i % vals.len()]).collect();
            Ok(heap.alloc(RObject::Integer(out)))
        }
        Some(RObject::Logical(vals)) => {
            if vals.is_empty() {
                return Ok(heap.alloc(RObject::Logical(vec![r_core::object::NA_INTEGER; target])));
            }
            let out: Vec<i32> = (0..target).map(|i| vals[i % vals.len()]).collect();
            Ok(heap.alloc(RObject::Logical(out)))
        }
        Some(RObject::Real(vals)) => {
            if vals.is_empty() {
                return Ok(heap.alloc(RObject::Real(vec![
                    f64::from_bits(
                        r_core::object::NA_REAL_BITS
                    );
                    target
                ])));
            }
            let out: Vec<f64> = (0..target).map(|i| vals[i % vals.len()]).collect();
            Ok(heap.alloc(RObject::Real(out)))
        }
        Some(RObject::String(vals)) => {
            let na_str = interner.intern_string("\0NA");
            if vals.is_empty() {
                return Ok(heap.alloc(RObject::String(vec![na_str; target])));
            }
            let out: Vec<r_core::intern::InternedStr> =
                (0..target).map(|i| vals[i % vals.len()]).collect();
            Ok(heap.alloc(RObject::String(out)))
        }
        Some(RObject::Raw(vals)) => {
            if vals.is_empty() {
                return Ok(heap.alloc(RObject::Raw(vec![0u8; target])));
            }
            let out: Vec<u8> = (0..target).map(|i| vals[i % vals.len()]).collect();
            Ok(heap.alloc(RObject::Raw(out)))
        }
        Some(RObject::Complex(vals)) => {
            let na = r_core::object::RComplex {
                r: f64::from_bits(r_core::object::NA_REAL_BITS),
                i: f64::from_bits(r_core::object::NA_REAL_BITS),
            };
            if vals.is_empty() {
                return Ok(heap.alloc(RObject::Complex(vec![na; target])));
            }
            let out: Vec<r_core::object::RComplex> =
                (0..target).map(|i| vals[i % vals.len()]).collect();
            Ok(heap.alloc(RObject::Complex(out)))
        }
        Some(RObject::List(vals)) => {
            // Empty input pads with NULL exactly as GNU — length.out NULL
            // elements, not a zero-length answer.
            if vals.is_empty() {
                return Ok(heap.alloc(RObject::List(vec![ValueId::NIL; target])));
            }
            let out: Vec<ValueId> = (0..target).map(|i| vals[i % vals.len()]).collect();
            Ok(heap.alloc(RObject::List(out)))
        }
        Some(RObject::Expression(vals)) => {
            // Expressions pad with NULL and recycle exactly as lists do —
            // GNU's expression vector shares the replication rules.
            if vals.is_empty() {
                return Ok(heap.alloc(RObject::Expression(vec![ValueId::NIL; target])));
            }
            let out: Vec<ValueId> = (0..target).map(|i| vals[i % vals.len()]).collect();
            Ok(heap.alloc(RObject::Expression(out)))
        }
        // NULL and non-vector admissions exactly as GNU's replicate.c —
        // NULL cannot replicate to nonzero length, environments and other
        // non-vector forms reject outright.
        None => {
            if target == 0 {
                Ok(heap.alloc(RObject::Integer(Vec::new())))
            } else {
                Err(
                    EvalError::Condition("cannot replicate NULL to a non-zero length".to_string())
                        .into(),
                )
            }
        }
        Some(RObject::Nil) => {
            if target == 0 {
                Ok(heap.alloc(RObject::Integer(Vec::new())))
            } else {
                Err(
                    EvalError::Condition("cannot replicate NULL to a non-zero length".to_string())
                        .into(),
                )
            }
        }
        Some(_) => Err(EvalError::Condition("attempt to replicate non-vector".to_string()).into()),
    }
}

/// Whole-vector replication for existing Rust callers. The returned
/// payload has no names or class, just like the rep.int default.
pub fn repeat_elements(
    heap: &mut Heap,
    _interner: &mut SymbolInterner,
    value: ValueId,
    times: i64,
    _drop_names: bool,
) -> EvalResult {
    let times =
        usize::try_from(times).map_err(|_| EvalError::TypeError("invalid 'times' value"))?;
    rep_each(heap, value, times, 1)
}
