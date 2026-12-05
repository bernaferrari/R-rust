use super::*;

/// Binary arithmetic with GNU coercion and recycling semantics.
///
/// Arguments arrive unevaluated; each is evaluated in the caller's
/// environment and forced. Integer+integer stays integer (except division,
/// which is always real); any real operand yields real. Length recycling
/// requires the longer length be a multiple of the shorter.
/// Normalize POSIXlt's integer civil fields into the day count mktime
/// arranges. Month zero-basing normalizes across year boundaries and the
/// one-based month day then carries linearly into neighbouring months —
/// January 31st with mon advanced by one reads March 2nd/3rd exactly as
/// GNU's unclamped POSIXlt mutation lattice arranges, while mday zero and
/// negative values walk backwards through the prior month.
fn normalized_posixlt_local_days(year1900: i64, mon0: i64, mday: i64) -> i64 {
    let total_months = (year1900 + 1900) * 12 + mon0;
    let year = total_months.div_euclid(12);
    let month0 = total_months.rem_euclid(12);
    let month_start = r_core::civil::days_from_civil(year, month0 as u32 + 1, 1);
    month_start + mday - 1
}

/// POSIXlt components reading their instants exactly as GNU's mktime
/// arranges — unbalanced components recycling to the abstract time-point
/// length, out-of-range civil fields normalizing rather than clamping,
/// missing components yielding NA and non-finite seconds carrying their
/// bits verbatim. Shared by the as.POSIXct conversion, sequence endpoint
/// preparation, and the arithmetic operand lattice.
fn posixlt_to_epochs_in_zone(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    zone_name: &str,
) -> Result<Option<Vec<f64>>, RSignal> {
    let fields = match heap.object(value) {
        Some(RObject::List(f)) => f.clone(),
        _ => return Ok(None),
    };
    let names_attr = get_attrib(heap, interner, value, "names").unwrap_or(ValueId::NIL);
    let names: Vec<String> = match heap.object(names_attr) {
        Some(RObject::String(vals)) => vals
            .iter()
            .map(|v| interner.string_text(*v).to_string())
            .collect(),
        _ => Vec::new(),
    };
    let comp = |key: &str| -> Option<Vec<f64>> {
        let idx = names.iter().position(|n| n == key)?;
        if let Some(RObject::Real(vals)) = heap.object(fields[idx]) {
            Some(vals.clone())
        } else if let Some(RObject::Integer(vals)) = heap.object(fields[idx]) {
            Some(vals.iter().map(|&v| v as f64).collect())
        } else {
            None
        }
    };
    let component_len = |idx: usize| -> usize {
        match heap.object(fields[idx]) {
            Some(RObject::Real(vals)) => vals.len(),
            Some(RObject::Integer(vals)) | Some(RObject::Logical(vals)) => vals.len(),
            Some(RObject::String(vals)) => vals.len(),
            Some(RObject::List(vals)) => vals.len(),
            _ => 0,
        }
    };
    match (
        comp("year"),
        comp("mon"),
        comp("mday"),
        comp("hour"),
        comp("min"),
        comp("sec"),
    ) {
        (Some(yrs), Some(mons), Some(mdays), Some(hours), Some(mins), Some(secs)) => {
            // POSIXlt is an abstract vector whose length is the maximum
            // component length. Empty objects convert empty; in a
            // non-empty object GNU's balancing lattice rejects any
            // present zero-length component before recycling the rest.
            let n = (0..fields.len()).map(&component_len).max().unwrap_or(0);
            if n == 0 {
                return Ok(Some(Vec::new()));
            }
            for (idx, _) in fields.iter().enumerate() {
                if component_len(idx) == 0 {
                    return Err(EvalError::Condition(format!(
                        "zero-length component [[{}]] in non-empty \"POSIXlt\" structure",
                        idx + 1
                    ))
                    .into());
                }
            }
            let at = |values: &Vec<f64>, i: usize| values[i % values.len()];
            let isdsts = comp("isdst");
            let mut out = Vec::with_capacity(n);
            for i in 0..n {
                let sec = at(&secs, i);
                let yr = at(&yrs, i);
                let mon = at(&mons, i);
                let mday = at(&mdays, i);
                let hour = at(&hours, i);
                let min = at(&mins, i);
                let na_cast = r_core::object::NA_INTEGER as f64;
                if !sec.is_finite() {
                    out.push(sec);
                    continue;
                }
                if !yr.is_finite()
                    || !mon.is_finite()
                    || !mday.is_finite()
                    || !hour.is_finite()
                    || !min.is_finite()
                    || yr == na_cast
                    || mon == na_cast
                    || mday == na_cast
                    || hour == na_cast
                    || min == na_cast
                {
                    out.push(f64::from_bits(r_core::object::NA_REAL_BITS));
                    continue;
                }
                // GNU's internal tzcode mktime00 checks tm_year + 1900 against
                // 32-bit INT_MIN..=INT_MAX (PR#19038) and returns NA on overflow.
                let year1900 = yr as i64;
                if !(i32::MIN as i64..=i32::MAX as i64).contains(&(year1900 + 1900)) {
                    out.push(f64::from_bits(r_core::object::NA_REAL_BITS));
                    continue;
                }
                // mktime consumes the integral civil fields, preserving a
                // fractional seconds component exactly as the conversion's
                // OS lattice arranges. Rust's `as` truncation is C's
                // integer conversion direction for the finite in-range
                // values POSIXlt carries here.
                let days = normalized_posixlt_local_days(year1900, mon as i64, mday as i64);
                let local = days as f64 * 86400.0
                    + (hour as i64) as f64 * 3600.0
                    + (min as i64) as f64 * 60.0
                    + sec;
                // GNU's POSIXlt-to-instant conversion never trusts the
                // element zone abbreviation or gmtoff: both are formatting
                // metadata and can be stale after POSIXlt's deliberately
                // shallow relabeling. mktime reinterprets the civil fields
                // through the object's governing tzone, with only the
                // element isdst flag participating in the seasonal choice.
                let isdst = isdsts
                    .as_ref()
                    .map(|v| at(v, i))
                    .filter(|v| v.is_finite())
                    .unwrap_or(-1.0) as i64;
                match crate::strptime::tz_offset_for_local_isdst(zone_name, local, isdst) {
                    Some(gmtoff) => out.push(local - gmtoff),
                    None => out.push(f64::from_bits(r_core::object::NA_REAL_BITS)),
                }
            }
            Ok(Some(out))
        }
        _ => Ok(None),
    }
}

/// Convert a POSIXlt object through its governing zone exactly as
/// as.POSIXct.POSIXlt arranges when the conversion's tz argument is
/// missing. Malformed unbalanced structures propagate GNU's balancing
/// error rather than indexing beyond the component storage.
pub fn posixlt_to_epochs(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
) -> Result<Option<Vec<f64>>, RSignal> {
    let zone_name = get_attrib(heap, interner, value, "tzone")
        .map(|tz| string_vec(heap, interner, tz))
        .and_then(|zones| zones.into_iter().next())
        .filter(|zone| !zone.is_empty())
        .unwrap_or_else(|| "UTC".to_string());
    posixlt_to_epochs_in_zone(heap, interner, value, &zone_name)
}

/// Whether the object carries POSIXlt in its class vector exactly as the
/// class lattice arranges.
pub fn is_posixlt_classed(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> bool {
    match get_attrib(heap, interner, value, "class") {
        Some(cls) => string_vec(heap, interner, cls)
            .iter()
            .any(|c| c == "POSIXlt"),
        None => false,
    }
}

/// seq.Date/seq.POSIXt — calendar-aware sequence generation. Fixed units
/// (sec/min/hour/day/week) are linear epoch arithmetic; DSTday and the
/// month/quarter/year units walk the civil calendar in the sequence's zone
/// exactly as GNU's POSIXlt component mutation does, including unclamped
/// day overflow. The result carries the input's class — Date, or
/// POSIXct/POSIXt with the tzone attribute riding through.
pub fn seq_datetime(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    from: ValueId,
    to: Option<ValueId>,
    spec: &str,
    length_out: Option<ValueId>,
) -> EvalResult {
    // Parse GNU's unit spec: an optional signed multiplier then the unit
    // word — "day", "2 weeks", "-1 month" all legal, plural optional.
    let cleaned = spec.trim();
    let split = cleaned.find(char::is_alphabetic).unwrap_or(cleaned.len());
    let mult: i64 = cleaned[..split].trim().parse().unwrap_or(1);
    let raw_unit = cleaned[split..].trim();
    // GNU resolves the unit word through pmatch exactly as seq.POSIXt:
    // singular spellings and unambiguous abbreviations canonicalize,
    // case remains significant (DSTdays alone carries capitals), and
    // ambiguous prefixes such as "m" are invalid.
    let unit_choices = [
        "secs", "mins", "hours", "days", "weeks", "months", "years", "DSTdays", "quarters",
    ];
    let matches: Vec<&str> = unit_choices
        .iter()
        .copied()
        .filter(|choice| choice.starts_with(raw_unit))
        .collect();
    let unit = if matches.len() == 1 {
        matches[0].to_string()
    } else {
        String::new()
    };
    let posix = is_posixct_classed(heap, interner, from);
    let from_v = first_real(heap, from).map_err(RSignal::from)?;
    let zone = if posix {
        get_attrib(heap, interner, from, "tzone")
            .map(|tz| string_vec(heap, interner, tz))
            .and_then(|zones| zones.into_iter().find(|zone| !zone.is_empty()))
            .unwrap_or_else(|| match crate::strptime::session_zone(heap) {
                zone if !zone.is_empty() => zone,
                _ => "UTC".to_string(),
            })
    } else {
        "UTC".to_string()
    };

    // Fixed-unit sizes: days for Date input, seconds for POSIXct.
    let fixed: Option<f64> = match unit.as_str() {
        "days" => Some(if posix { 86400.0 } else { 1.0 }),
        "weeks" => Some(if posix { 7.0 * 86400.0 } else { 7.0 }),
        "hours" if posix => Some(3600.0),
        "mins" if posix => Some(60.0),
        "secs" if posix => Some(1.0),
        _ => None,
    };
    // Calendar months per step for the civil units.
    let months: Option<i64> = match unit.as_str() {
        "months" => Some(1),
        "quarters" => Some(3),
        "years" => Some(12),
        _ => None,
    };
    let dstday = posix && unit == "DSTdays";
    if fixed.is_none() && months.is_none() && !dstday {
        return Err(EvalError::Condition("invalid string for 'by'".to_string()).into());
    }

    let step = |value: f64, k: i64| -> f64 {
        if let Some(size) = fixed {
            return value + (k * mult) as f64 * size;
        }
        // POSIXct calendar units read the instant's civil fields in the
        // sequence zone exactly as as.POSIXlt does. The local reading is
        // the instant plus the zone offset; flooring (never truncating)
        // keeps pre-epoch and fractional-second remainders positive.
        let local_value = if posix {
            value + crate::strptime::tz_offset_at(&zone, value)
        } else {
            value
        };
        let (days, remainder) = if posix {
            let day = (local_value / 86400.0).floor() as i64;
            (day, local_value - day as f64 * 86400.0)
        } else {
            (value as i64, 0.0)
        };
        let out_days = if dstday {
            // DSTday is a civil-day step rather than a fixed 86400-second
            // increment: the local time-of-day remainder rides unchanged
            // while the calendar date advances exactly as POSIXlt$mday
            // stepping arranges.
            days + k * mult
        } else {
            let mstep = months.unwrap_or(0) * mult * k;
            let (y, m, d) = civil_from_days(days);
            let total = y * 12 + (m as i64 - 1) + mstep;
            let target_y = total.div_euclid(12);
            let target_m0 = total.rem_euclid(12);
            // GNU mutates POSIXlt$mon and leaves mday untouched. mktime
            // then normalizes the overflow rather than clamping it:
            // January 31 plus one month reads March 2nd/3rd exactly as
            // the oracle arranges.
            let month_start = r_core::civil::days_from_civil(target_y, target_m0 as u32 + 1, 1);
            month_start + d as i64 - 1
        };
        if posix {
            let local = out_days as f64 * 86400.0 + remainder;
            // The seq.POSIXt lattice sets isdst <- -1 before reconverting.
            // Nonexistent civil readings therefore answer NA exactly as
            // GNU's mktime conversion; ambiguous readings take GNU's
            // daylight-first negative-isdst choice.
            match crate::strptime::tz_offset_for_local_isdst(&zone, local, -1) {
                Some(offset) => local - offset,
                None => f64::from_bits(r_core::object::NA_REAL_BITS),
            }
        } else {
            out_days as f64
        }
    };

    let mut out: Vec<f64> = Vec::new();
    if let Some(lo) = length_out {
        let n = first_real(heap, lo).map_err(RSignal::from)? as i64;
        for k in 0..n.max(0) {
            out.push(step(from_v, k));
        }
    } else if let Some(to_id) = to {
        let to_v = first_real(heap, to_id).map_err(RSignal::from)?;
        let forward = to_v >= from_v;
        let mut k: i64 = 0;
        for _ in 0..100_000_000 {
            let v = step(from_v, k);
            if forward && v > to_v {
                break;
            }
            if !forward && v < to_v {
                break;
            }
            out.push(v);
            k += 1;
            // Safety: mult sign determines direction; when negative the
            // fixed/civil steps already walk backwards.
            if mult < 0 && forward {
                break;
            }
        }
        let _ = k;
    } else {
        return Err(EvalError::TypeError("seq requires to or length.out").into());
    }

    let value = heap.alloc(RObject::Real(out));
    if posix {
        let class = heap.alloc(RObject::String(vec![
            interner.intern_string("POSIXct"),
            interner.intern_string("POSIXt"),
        ]));
        let classed =
            copy_with_attrib(heap, interner, value, "class", class).map_err(RSignal::from)?;
        // The tzone attribute rides through exactly as GNU's seq.POSIXt.
        if let Some(tz) = get_attrib(heap, interner, from, "tzone") {
            copy_with_attrib(heap, interner, classed, "tzone", tz).map_err(RSignal::from)
        } else {
            Ok(classed)
        }
    } else {
        let class = heap.alloc(RObject::String(vec![interner.intern_string("Date")]));
        copy_with_attrib(heap, interner, value, "class", class).map_err(RSignal::from)
    }
}

/// Days in a civil month — leap Februaries on the proleptic Gregorian
/// calendar exactly as Hinnant's conversion assumes.
pub fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

/// Whether the object carries the difftime class.
pub fn is_difftime_classed(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> bool {
    get_attrib(heap, interner, value, "class")
        .and_then(|id| match heap.object(id) {
            Some(RObject::String(vals)) => {
                Some(vals.iter().any(|v| interner.string_text(*v) == "difftime"))
            }
            _ => None,
        })
        .unwrap_or(false)
}

/// The difftime units attribute — seconds per unit in the lattice exactly
/// as GNU: secs 1, mins 60, hours 3600, days 86400, weeks 604800.
pub fn difftime_units(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> String {
    get_attrib(heap, interner, value, "units")
        .and_then(|id| match heap.object(id) {
            Some(RObject::String(vals)) if !vals.is_empty() => {
                Some(interner.string_text(vals[0]).to_string())
            }
            _ => None,
        })
        .unwrap_or_else(|| "secs".to_string())
}

/// Seconds per difftime unit exactly as GNU's conversion lattice.
pub fn unit_seconds(units: &str) -> f64 {
    match units {
        "mins" => 60.0,
        "hours" => 3600.0,
        "days" => 86400.0,
        "weeks" => 604800.0,
        _ => 1.0,
    }
}

/// GNU's auto unit selection for second-valued differences: the coarsest
/// unit dividing every finite value exactly, defaulting to secs exactly as
/// difftime's "auto" discipline.
pub fn auto_difftime_units(secs: &[f64]) -> (&'static str, f64) {
    // GNU's magnitude arrangement exactly — the smallest absolute finite
    // difference selects the unit tier, zeros counting exactly as the
    // difftime method arranges: all-zero differences read secs.
    let finite: Vec<f64> = secs.iter().filter(|v| v.is_finite()).copied().collect();
    if finite.is_empty() {
        return ("secs", 1.0);
    }
    let zz = finite.iter().map(|v| v.abs()).fold(f64::INFINITY, f64::min);
    if zz < 60.0 {
        ("secs", 1.0)
    } else if zz < 3600.0 {
        ("mins", 60.0)
    } else if zz < 86400.0 {
        ("hours", 3600.0)
    } else {
        ("days", 86400.0)
    }
}

/// Allocate a copy of the object's payload with no attribute chain — the
/// stamping operations rebuild class-bearing objects from bare numerics.
pub fn strip_all_attributes(heap: &mut Heap, value: ValueId) -> ValueId {
    let body = match heap.object(value) {
        Some(obj) => obj.clone(),
        None => return value,
    };
    heap.alloc(body)
}

/// `strptime(x, format, tz)` — GNU's datetime.c entry exactly: format-
/// directed scanning into POSIXlt rows, the tzone default reading the TZ
/// environment exactly as the empty-tz path arranges.
pub fn strptime_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let raw = raw_args(heap, args);
    let mut operands: Vec<ValueId> = Vec::new();
    for expr in &raw {
        let v = eval(heap, interner, *expr, caller_env)?;
        operands.push(force_if_promise(heap, interner, v)?);
    }
    if operands.len() < 2 {
        return Err(EvalError::TypeError("strptime requires input and format").into());
    }
    let inputs = string_vec(heap, interner, operands[0]);
    let formats = string_vec(heap, interner, operands[1]);
    if formats.is_empty() {
        return Err(EvalError::TypeError("invalid 'format' argument").into());
    }
    if formats
        .iter()
        .any(|format| crate::strptime::format_uses_input_zone_name(format))
    {
        return Err(EvalError::TypeError("use of %Z for input is not supported").into());
    }
    let zone = match operands.get(2) {
        Some(v) => string_operand(heap, interner, *v).unwrap_or_default(),
        None => String::new(),
    };
    // The empty tz reads the TZ environment exactly as GNU arranges,
    // unset answering UTC in the pinned batch world.
    let zone = if zone.is_empty() {
        match crate::strptime::session_zone(heap) {
            v if !v.is_empty() => v,
            _ => "UTC".to_string(),
        }
    } else {
        zone
    };
    let mut scan_warnings: Vec<String> = Vec::new();
    let rows = crate::strptime::strptime_rows_collect(&inputs, &formats, &zone, &mut scan_warnings);
    if !scan_warnings.is_empty() {
        // GNU's warning attribution exactly — strptime is an R-level
        // closure in the oracle so the innermost frame's call deparses
        // as `strptime(<args>)`; the primitive here reconstructs that
        // call from the unevaluated argument lattice exactly as the
        // user's invocation arranges, deparse1s rendering the one-line
        // form exactly as PrintWarnings arranges.
        let head = heap.alloc(RObject::Symbol {
            name: interner.intern_symbol("strptime"),
            value: ValueId::NIL,
            internal: ValueId::NIL,
        });
        let mut node = ValueId::NIL;
        let mut exprs: Vec<(ValueId, ValueId)> = Vec::new();
        let mut cursor = args;
        while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
            exprs.push((car, tag));
            if cdr == ValueId::NIL {
                break;
            }
            cursor = cdr;
        }
        for (car, tag) in exprs.iter().rev() {
            node = heap.alloc(RObject::Pairlist {
                car: *car,
                cdr: node,
                tag: *tag,
            });
        }
        let call = heap.alloc(RObject::Language {
            car: head,
            cdr: node,
            tag: ValueId::NIL,
        });
        let saved_override = heap.conditions.warning_call_override;
        heap.conditions.warning_call_override = call;
        let mut warn_res = Ok(());
        for text in scan_warnings {
            if let Err(err) =
                signal_warning_conditional_newline(heap, interner, &text, caller_env, false)
            {
                warn_res = Err(err);
                break;
            }
        }
        heap.conditions.warning_call_override = saved_override;
        warn_res?;
    }
    let assembled = crate::strptime::assemble(heap, interner, &rows, &zone);
    Ok(posixlt_carry_names_recycled(
        heap,
        interner,
        assembled,
        operands[0],
        rows.len(),
    ))
}

/// GNU's names propagation with recycling for `strptime`: copies `names(input)`
/// onto the `year` component of `lt`, recycling to `target_len` when `format`
/// is longer than `input`.
fn posixlt_carry_names_recycled(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    lt: ValueId,
    input: ValueId,
    target_len: usize,
) -> ValueId {
    let Some(names_id) = get_attrib(heap, interner, input, "names") else {
        return lt;
    };
    let effective_names = match heap.object(names_id).cloned() {
        Some(RObject::String(nms)) if !nms.is_empty() && target_len > nms.len() => {
            let recycled: Vec<_> = (0..target_len).map(|j| nms[j % nms.len()]).collect();
            heap.alloc(RObject::String(recycled))
        }
        _ => names_id,
    };
    if let Some(RObject::List(fields)) = heap.object(lt).cloned() {
        let names_attr = get_attrib(heap, interner, lt, "names").unwrap_or(ValueId::NIL);
        let component_names: Vec<String> = match heap.object(names_attr) {
            Some(RObject::String(vals)) => vals
                .iter()
                .map(|v| interner.string_text(*v).to_string())
                .collect(),
            _ => Vec::new(),
        };
        let mut updated = Vec::with_capacity(fields.len());
        for (index, field) in fields.iter().enumerate() {
            if component_names
                .get(index)
                .is_some_and(|name| name == "year")
                && matches!(
                    heap.object(*field),
                    Some(RObject::Real(_)) | Some(RObject::Integer(_))
                )
            {
                match copy_with_attrib(heap, interner, *field, "names", effective_names) {
                    Ok(v) => updated.push(v),
                    Err(_) => updated.push(*field),
                }
            } else {
                updated.push(*field);
            }
        }
        let body = heap.alloc(RObject::List(updated));
        let mut out = body;
        for key in ["names", "class", "tzone", "balanced"] {
            if let Some(val) = get_attrib(heap, interner, lt, key)
                && let Ok(v) = copy_with_attrib(heap, interner, out, key, val)
            {
                out = v;
            }
        }
        out
    } else {
        lt
    }
}

/// as.POSIXlt — character input parses through the strptime machinery with
/// GNU's format detection, numeric input decomposes epoch seconds into the
/// broken-down shape exactly as the POSIXct conversion arranges.
/// GNU's names propagation exactly — the input's element names riding
/// onto every vector component of the assembled POSIXlt exactly as the
/// conversion arranges.
pub fn posixlt_carry_names(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    lt: ValueId,
    input: ValueId,
) -> ValueId {
    let names = match get_attrib(heap, interner, input, "names") {
        Some(n) => n,
        None => return lt,
    };
    if let Some(RObject::List(fields)) = heap.object(lt).cloned() {
        let names_attr = get_attrib(heap, interner, lt, "names").unwrap_or(ValueId::NIL);
        let component_names: Vec<String> = match heap.object(names_attr) {
            Some(RObject::String(vals)) => vals
                .iter()
                .map(|v| interner.string_text(*v).to_string())
                .collect(),
            _ => Vec::new(),
        };
        let mut updated = Vec::with_capacity(fields.len());
        for (index, field) in fields.iter().enumerate() {
            // GNU's POSIXlt names lattice carries the time-point names on
            // the year component alone — names.POSIXlt reads names(x$year)
            // exactly as datetime.R arranges.
            if component_names
                .get(index)
                .is_some_and(|name| name == "year")
                && matches!(
                    heap.object(*field),
                    Some(RObject::Real(_)) | Some(RObject::Integer(_))
                )
            {
                match copy_with_attrib(heap, interner, *field, "names", names) {
                    Ok(v) => updated.push(v),
                    Err(_) => updated.push(*field),
                }
            } else {
                updated.push(*field);
            }
        }
        let body = heap.alloc(RObject::List(updated));
        // The attribute chain rides the fresh list exactly as copy
        // semantics arrange.
        let mut out = body;
        for key in ["names", "class", "tzone", "balanced"] {
            if let Some(val) = get_attrib(heap, interner, lt, key)
                && let Ok(v) = copy_with_attrib(heap, interner, out, key, val)
            {
                out = v;
            }
        }
        out
    } else {
        lt
    }
}

// Choose a common format for the finite strings. GNU recognizes the
// missing-value sentinel and signed infinities independently of format.
fn parse_posix_character(
    inputs: &[String],
    zone: &str,
) -> Result<Vec<crate::strptime::Broken>, EvalError> {
    let formats = [
        "%Y-%m-%d %H:%M:%OS",
        "%Y/%m/%d %H:%M:%OS",
        "%Y-%m-%d %H:%M",
        "%Y/%m/%d %H:%M",
        "%Y-%m-%d",
        "%Y/%m/%d",
    ];
    let present: Vec<String> = inputs
        .iter()
        .filter(|input| !matches!(input.as_str(), "\0NA" | "Inf" | "-Inf"))
        .cloned()
        .collect();
    for format in formats.map(|format| [format.to_owned()]) {
        let probe = crate::strptime::strptime_rows(&present, &format, zone);
        if probe.iter().all(|row| row.valid) {
            let mut rows = crate::strptime::strptime_rows(inputs, &format, zone);
            for (row, input) in rows.iter_mut().zip(inputs) {
                let seconds = match input.as_str() {
                    "Inf" => f64::INFINITY,
                    "-Inf" => f64::NEG_INFINITY,
                    _ => continue,
                };
                *row = crate::strptime::broken_from_epoch(seconds);
            }
            return Ok(rows);
        }
    }
    Err(EvalError::TypeError(
        "character string is not in a standard unambiguous format",
    ))
}

pub fn as_posixlt_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (slots, _dots) = eval_matched_args_dots(heap, interner, args, caller_env, &["x", "tz"])?;
    let x_operand = slots[0].ok_or(EvalError::TypeError("as.POSIXlt requires input"))?;
    let operands = match slots[1] {
        Some(tz_val) => vec![x_operand, tz_val],
        None => vec![x_operand],
    };
    let mut zone = match operands.get(1) {
        Some(v) => string_operand(heap, interner, *v).unwrap_or_default(),
        None => String::new(),
    };
    // as.POSIXlt.character resets an explicitly non-empty tzone attribute
    // to the scalar spelling after strptime's expanded triple exactly as
    // GNU's method arranges.
    let explicit_zone = zone.clone();
    let date_input = is_date_classed(heap, interner, operands[0]);
    let explicit_tz_operand = operands.get(1).is_some();
    // GNU's object-zone lattice exactly as as.POSIXlt.POSIXct arranges —
    // absent an explicit zone the input's own tzone answers before the
    // session arrangement. Date input is different: its method defaults
    // to UTC rather than inheriting either object metadata or the session.
    if !date_input
        && zone.is_empty()
        && let Some(tzone) = get_attrib(heap, interner, operands[0], "tzone")
    {
        let zones = string_vec(heap, interner, tzone);
        if let Some(first) = zones.first()
            && !first.is_empty()
        {
            zone = first.clone();
        }
    }
    if zone.is_empty() {
        if date_input {
            if !explicit_tz_operand {
                zone = "UTC".to_string();
            }
        } else {
            zone = match crate::strptime::session_zone(heap) {
                v if !v.is_empty() => v,
                _ => "UTC".to_string(),
            };
        }
    }
    let mut input_val = operands[0];
    if is_factor(heap, interner, input_val) {
        let coerced = coerce_character(heap, interner, input_val)?;
        input_val = if let Some(nm) = get_attrib(heap, interner, input_val, "names") {
            copy_with_attrib(heap, interner, coerced, "names", nm).map_err(RSignal::from)?
        } else {
            coerced
        };
    }
    match heap.object(input_val) {
        Some(RObject::String(_)) => {
            let inputs = string_vec(heap, interner, input_val);
            let rows = parse_posix_character(&inputs, &zone)?;
            let mut assembled = crate::strptime::assemble(heap, interner, &rows, &zone);
            if !explicit_zone.is_empty() {
                let scalar = heap.alloc(RObject::String(vec![
                    interner.intern_string(&explicit_zone),
                ]));
                assembled = copy_with_attrib(heap, interner, assembled, "tzone", scalar)
                    .map_err(RSignal::from)?;
            }
            Ok(posixlt_carry_names(heap, interner, assembled, input_val))
        }
        Some(RObject::Real(_)) | Some(RObject::Integer(_)) => {
            let values: Vec<f64> = match heap.object(operands[0]) {
                Some(RObject::Real(vals)) => vals.clone(),
                Some(RObject::Integer(vals)) => vals
                    .iter()
                    .map(|&v| {
                        if v == r_core::object::NA_INTEGER {
                            f64::from_bits(r_core::object::NA_REAL_BITS)
                        } else {
                            v as f64
                        }
                    })
                    .collect(),
                _ => Vec::new(),
            };
            // GNU's Date lattice exactly — a Date input is a calendar
            // reading, not an instant to shift through the target zone.
            // The broken-down fields read midnight on the floor of the day
            // count, gmtoff staying zero and the requested zone spelling
            // riding the element exactly as Date2POSIXlt arranges.
            let is_date = is_date_classed(heap, interner, operands[0]);
            let rows: Vec<crate::strptime::Broken> = values
                .iter()
                .map(|&v| {
                    if is_date {
                        if !v.is_finite() {
                            return crate::strptime::broken_from_epoch(v);
                        }
                        let days = v.floor();
                        if days.abs() > 1_000_000_000_000.0 {
                            let mut row = crate::strptime::broken_from_epoch(f64::NAN);
                            row.sec = v;
                            return row;
                        }
                        let days_i = days as i64;
                        let (y, m, d) = r_core::civil::civil_from_days(days_i);
                        let year1900 = y - 1900;
                        if !((i32::MIN as i64 + 1)..=i32::MAX as i64).contains(&year1900) {
                            let mut row = crate::strptime::broken_from_epoch(f64::NAN);
                            row.sec = v;
                            return row;
                        }
                        let jan1 = r_core::civil::days_from_civil(y, 1, 1);
                        return crate::strptime::Broken {
                            sec: 0.0,
                            min: 0,
                            hour: 0,
                            mday: d as i64,
                            mon: m as i64 - 1,
                            year: year1900,
                            wday: r_core::civil::weekday_of(days_i) as i64,
                            yday: days_i - jan1,
                            isdst: 0,
                            gmtoff: 0.0,
                            zone_override: Some(if zone.is_empty() {
                                "UTC".to_string()
                            } else {
                                zone.clone()
                            }),
                            valid: true,
                            has_date: true,
                        };
                    }
                    // The clock reading lands in the zone exactly as GNU's
                    // localtime arranges — the instant plus its DST-aware zone
                    // offset reading the civil components, gmtoff carrying the
                    // instant's own offset exactly as the tz lattice arranges.
                    let scaled = v;
                    let offset = crate::strptime::tz_offset_at(&zone, scaled);
                    let mut row = crate::strptime::broken_from_epoch(if scaled.is_finite() {
                        scaled + offset
                    } else {
                        scaled
                    });
                    row.gmtoff = offset;
                    row.isdst = if is_date {
                        0
                    } else {
                        i64::from(crate::strptime::zone_isdst_at(&zone, scaled))
                    };
                    if is_date {
                        row.zone_override =
                            Some(if zone.is_empty() { "UTC" } else { &zone }.to_string());
                    } else if scaled.is_finite()
                        && let Some(abbrev) = crate::strptime::zone_abbrev_at(&zone, scaled)
                    {
                        // The era-aware element zone exactly as GNU's
                        // localtime arranges — the instant's own era
                        // abbreviation riding the component even when the
                        // tzone attribute carries the modern pair.
                        row.zone_override = Some(abbrev);
                    }
                    row
                })
                .collect();
            let mut assembled = crate::strptime::assemble(heap, interner, &rows, &zone);
            if is_date && explicit_tz_operand {
                let scalar = heap.alloc(RObject::String(vec![
                    interner.intern_string(&explicit_zone),
                ]));
                assembled = copy_with_attrib(heap, interner, assembled, "tzone", scalar)
                    .map_err(RSignal::from)?;
            }
            Ok(posixlt_carry_names(heap, interner, assembled, operands[0]))
        }
        Some(RObject::Logical(values)) => {
            if values.iter().any(|&v| v != r_core::object::NA_INTEGER) {
                return Err(EvalError::TypeError("as.POSIXlt unsupported input").into());
            }
            let na = f64::from_bits(r_core::object::NA_REAL_BITS);
            let rows: Vec<crate::strptime::Broken> = values
                .iter()
                .map(|_| crate::strptime::broken_from_epoch(na))
                .collect();
            let assembled = crate::strptime::assemble(heap, interner, &rows, &zone);
            Ok(posixlt_carry_names(heap, interner, assembled, operands[0]))
        }
        Some(RObject::Nil) => {
            let assembled = crate::strptime::assemble(heap, interner, &[], &zone);
            Ok(assembled)
        }
        // POSIXlt input relabels exactly as GNU's method arranges — the
        // clock reading unchanged, the zone attribute and components
        // carrying the requested zone exactly as the relabel lattice.
        Some(RObject::List(_)) => {
            let had_tz = operands.get(1).is_some();
            if !had_tz {
                return Ok(operands[0]);
            }
            let zone_str = heap.alloc(RObject::String(vec![interner.intern_string(&zone)]));
            let out = copy_with_attrib(heap, interner, operands[0], "tzone", zone_str)
                .map_err(RSignal::from)?;
            // GNU's POSIXlt relabel is deliberately shallow: the civil
            // fields, element zone abbreviations and gmtoff values remain
            // untouched; only the tzone attribute reads the requested zone.
            Ok(out)
        }
        _ => Err(EvalError::TypeError("as.POSIXlt unsupported input").into()),
    }
}

/// Howard Hinnant's civil-from-days conversion — epoch day count to
/// (year, month, day) exactly as the proleptic Gregorian calendar.
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = if m <= 2 { y + 1 } else { y };
    (year, m, d)
}

pub(super) fn olsonnames_builtin(heap: &mut Heap, interner: &mut SymbolInterner) -> EvalResult {
    // The IANA timezone database relative paths sorted exactly as
    // GNU's OlsonNames — zoneinfo walks excluding metadata files.
    let mut zones: Vec<String> = Vec::new();
    let root = std::path::Path::new("/usr/share/zoneinfo");
    let mut stack: Vec<std::path::PathBuf> = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().to_string();
                if name.starts_with('.') || name == "+VERSION" || name == "posix" || name == "right"
                {
                    continue;
                }
                if path.is_dir() {
                    stack.push(path);
                } else if let Ok(rel) = path.strip_prefix(root) {
                    let rel_text = rel.to_string_lossy().to_string();
                    if !rel_text.contains(".tab") && !rel_text.starts_with("zone.") {
                        zones.push(rel_text);
                    }
                }
            }
        }
    }
    if zones.is_empty() {
        zones.extend(crate::strptime::portable_zone_names());
    }
    zones.sort();
    zones.dedup();
    let interned: Vec<_> = zones.iter().map(|z| interner.intern_string(z)).collect();
    Ok(heap.alloc(RObject::String(interned)))
}

pub(super) fn date_builtin(heap: &mut Heap, interner: &mut SymbolInterner) -> EvalResult {
    // GNU's fixed-shape timestamp: abbreviated weekday and month,
    // space-padded day, colon time, year — 24 characters exactly.
    let secs = web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let days = secs.div_euclid(86400);
    let day_secs = secs.rem_euclid(86400);
    let (year, month, day) = civil_from_days(days);
    let weekday = (days + 4).rem_euclid(7);
    let wnames = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    let mnames = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let hour = day_secs / 3600;
    let minute = (day_secs % 3600) / 60;
    let second = day_secs % 60;
    let text = format!(
        "{} {} {:2} {:02}:{:02}:{:02} {}",
        wnames[weekday as usize],
        mnames[(month - 1) as usize],
        day,
        hour,
        minute,
        second,
        year
    );
    Ok(heap.alloc(RObject::String(vec![interner.intern_string(&text)])))
}

pub(super) fn as_date_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (slots, dots) = eval_matched_args_dots(
        heap,
        interner,
        args,
        caller_env,
        &["x", "format", "tryFormats", "optional"],
    )?;
    let input = slots[0].ok_or(EvalError::TypeError("as.Date requires an argument"))?;
    if get_attrib(heap, interner, input, "class").is_some()
        && let Some(result) = try_method_dispatch(heap, interner, "as.Date", args, caller_env)?
    {
        return Ok(result);
    }
    let tz_arg = dots
        .iter()
        .find(|(name, _)| name.as_deref() == Some("tz"))
        .and_then(|(_, value)| string_operand(heap, interner, *value))
        .unwrap_or_default();
    let origin_arg = dots
        .iter()
        .find(|(name, _)| name.as_deref() == Some("origin"))
        .map(|(_, value)| *value);
    let out: Vec<f64> = match heap.object(input) {
        Some(RObject::String(values)) => {
            let inputs: Vec<String> = values
                .iter()
                .map(|value| interner.string_text(*value).to_owned())
                .collect();
            let na = f64::from_bits(r_core::object::NA_REAL_BITS);
            let formats = if let Some(format) = slots[1] {
                let formats = string_vec(heap, interner, format);
                if formats.is_empty() {
                    return Err(EvalError::TypeError("invalid 'format' argument").into());
                }
                formats
            } else {
                let candidates = slots[2]
                    .map(|value| string_vec(heap, interner, value))
                    .unwrap_or_else(|| vec!["%Y-%m-%d".to_owned(), "%Y/%m/%d".to_owned()]);
                let sample = inputs
                    .iter()
                    .find(|input| !matches!(input.as_str(), "" | "\0NA" | "Inf" | "-Inf"));
                let Some(sample) = sample else {
                    let special: Vec<f64> = inputs
                        .iter()
                        .map(|s| match s.as_str() {
                            "Inf" => f64::INFINITY,
                            "-Inf" => f64::NEG_INFINITY,
                            _ => na,
                        })
                        .collect();
                    let result = date_result(heap, interner, special)?;
                    return if let Some(names) = get_attrib(heap, interner, input, "names") {
                        copy_with_attrib(heap, interner, result, "names", names)
                            .map_err(RSignal::from)
                    } else {
                        Ok(result)
                    };
                };
                let format = candidates.into_iter().find(|format| {
                    crate::strptime::strptime_rows(
                        std::slice::from_ref(sample),
                        std::slice::from_ref(format),
                        "UTC",
                    )[0]
                    .has_date
                });
                match format {
                    Some(format) => vec![format],
                    None if slots[3].is_some_and(|flag| logical_scalar(heap, flag)) => {
                        return date_result(heap, interner, vec![na; inputs.len()]);
                    }
                    None => {
                        return Err(EvalError::TypeError(
                            "character string is not in a standard unambiguous format",
                        )
                        .into());
                    }
                }
            };
            crate::strptime::strptime_rows(&inputs, &formats, "UTC")
                .into_iter()
                .zip(inputs.iter())
                .map(|(row, raw_s)| match raw_s.as_str() {
                    "Inf" => f64::INFINITY,
                    "-Inf" => f64::NEG_INFINITY,
                    _ if row.valid && row.has_date => r_core::civil::days_from_civil(
                        row.year + 1900,
                        (row.mon + 1) as u32,
                        row.mday as u32,
                    ) as f64,
                    _ => na,
                })
                .collect()
        }
        Some(RObject::Real(values)) => values.clone(),
        Some(RObject::Integer(values)) => values
            .iter()
            .map(|&v| {
                if v == r_core::object::NA_INTEGER {
                    f64::from_bits(r_core::object::NA_REAL_BITS)
                } else {
                    v as f64
                }
            })
            .collect(),
        Some(RObject::Logical(values)) => {
            if values.iter().any(|&v| v != r_core::object::NA_INTEGER) {
                return Err(
                    EvalError::TypeError("do not know how to convert to class \"Date\"").into(),
                );
            }
            vec![f64::from_bits(r_core::object::NA_REAL_BITS); values.len()]
        }
        Some(RObject::Nil) => Vec::new(),
        _ => Vec::new(),
    };
    let out: Vec<f64> = if let Some(origin_val) = origin_arg
        && !is_posixct_classed(heap, interner, input)
        && !is_date_classed(heap, interner, input)
        && matches!(
            heap.object(input),
            Some(RObject::Real(_)) | Some(RObject::Integer(_))
        ) {
        let origin_days = match heap.object(origin_val) {
            Some(RObject::String(vals)) if !vals.is_empty() => {
                let s = interner.string_text(vals[0]).to_owned();
                let candidates = ["%Y-%m-%d".to_owned(), "%Y/%m/%d".to_owned()];
                let mut parsed = None;
                for fmt in &candidates {
                    let row = &crate::strptime::strptime_rows(
                        std::slice::from_ref(&s),
                        std::slice::from_ref(fmt),
                        "UTC",
                    )[0];
                    if row.valid && row.has_date {
                        parsed = Some(r_core::civil::days_from_civil(
                            row.year + 1900,
                            (row.mon + 1) as u32,
                            row.mday as u32,
                        ) as f64);
                        break;
                    }
                }
                parsed.ok_or(EvalError::TypeError(
                    "character string is not in a standard unambiguous format",
                ))?
            }
            Some(RObject::Real(vals)) if !vals.is_empty() => vals[0],
            Some(RObject::Integer(vals)) if !vals.is_empty() => vals[0] as f64,
            _ => 0.0,
        };
        out.into_iter().map(|d| d + origin_days).collect()
    } else {
        out
    };
    // POSIXct input carries seconds — as.Date floors into days
    // exactly as GNU, euclidean division keeping pre-epoch
    // instants on their civil date.
    let out: Vec<f64> = if is_posixct_classed(heap, interner, input) {
        out.iter()
            .map(|&s| {
                if s.is_nan() {
                    s
                } else {
                    // GNU's zone lattice exactly — the civil date
                    // reading in the conversion zone exactly as
                    // as.Date.POSIXct arranges.
                    let offset = crate::strptime::tz_offset_at(&tz_arg, s);
                    ((s + offset) as i64).div_euclid(86400) as f64
                }
            })
            .collect()
    } else {
        out
    };
    let result = date_result(heap, interner, out)?;
    if let Some(names) = get_attrib(heap, interner, input, "names") {
        copy_with_attrib(heap, interner, result, "names", names).map_err(RSignal::from)
    } else {
        Ok(result)
    }
}

fn date_result(heap: &mut Heap, interner: &mut SymbolInterner, out: Vec<f64>) -> EvalResult {
    let value = heap.alloc(RObject::Real(out));
    let class = heap.alloc(RObject::String(vec![interner.intern_string("Date")]));
    copy_with_attrib(heap, interner, value, "class", class).map_err(RSignal::from)
}

pub(super) fn weekdays_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let mut days = numeric_vector(heap, operands[0]);
    // POSIXct input carries seconds — the calendar labels floor
    // into days exactly as the Date conversion does.
    if is_posixct_classed(heap, interner, operands[0]) {
        days = days
            .iter()
            .map(|&s| {
                if s.is_nan() {
                    s
                } else {
                    (s as i64).div_euclid(86400) as f64
                }
            })
            .collect();
    }
    let out: Vec<r_core::intern::InternedStr> = days
        .iter()
        .map(|&d| {
            if d.is_nan() {
                // GNU: quarters renders NA as the literal "QNA"
                // while weekdays and months use the NA sentinel.
                if id == QUARTERS {
                    interner.intern_string("QNA")
                } else {
                    interner.intern_string("\0NA")
                }
            } else {
                let day_count = d as i64;
                let text = match id {
                    WEEKDAYS => r_core::civil::WEEKDAY_NAMES
                        [r_core::civil::weekday_of(day_count) as usize]
                        .to_string(),
                    MONTHS => {
                        let (_, m, _) = r_core::civil::civil_from_days(day_count);
                        r_core::civil::MONTH_NAMES[(m - 1) as usize].to_string()
                    }
                    _ => {
                        let (_, m, _) = r_core::civil::civil_from_days(day_count);
                        format!("Q{}", (m - 1) / 3 + 1)
                    }
                };
                interner.intern_string(&text)
            }
        })
        .collect();
    Ok(heap.alloc(RObject::String(out)))
}

pub(super) fn as_posixct_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Parse ISO datetimes into seconds since epoch, stamping the
    // two-element POSIXct/POSIXt class and the tzone attribute
    // exactly as GNU. The tz argument arrives tagged.
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    // GNU's tz lattice exactly — the attribute spelling starts empty and
    // only an explicit tz argument (or a POSIXlt input's inherited first
    // tzone) rewrites it; the conversion zone falls through to the session
    // arrangement exactly as the empty spelling arranges.
    let mut tz = String::new();
    let mut tz_explicit = false;
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        if tag_name.as_deref() == Some("tz") {
            let v = eval(heap, interner, car, caller_env)?;
            if let Some(s) = string_operand(heap, interner, v) {
                tz = s;
                tz_explicit = true;
            }
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    // GNU's as.POSIXct.default arrangement exactly: an already-POSIXct
    // input with tz missing is the identical object, no reconstruction
    // and no timezone reset.
    if !tz_explicit && is_posixct_classed(heap, interner, operands[0]) {
        return Ok(operands[0]);
    }
    // GNU's as.POSIXct.POSIXlt arrangement exactly: the input's first
    // tzone supplies the conversion zone when the tz argument is missing.
    if !tz_explicit
        && is_posixlt_classed(heap, interner, operands[0])
        && let Some(tzone) = get_attrib(heap, interner, operands[0], "tzone")
        && let Some(RObject::String(zones)) = heap.object(tzone)
        && let Some(first) = zones.first()
    {
        tz = interner.string_text(*first).to_string();
    }
    // GNU's as.POSIXct.Date defaults tz = "UTC" when tz is omitted.
    if !tz_explicit && is_date_classed(heap, interner, operands[0]) {
        tz = "UTC".to_string();
    }
    // The conversion zone exactly as GNU's empty-spelling lattice
    // arranges — an empty tz reading the session zone, a named zone
    // reading itself, exactly as .Internal's tz resolution arranges.
    let conv_zone = if tz.is_empty() {
        match crate::strptime::session_zone(heap) {
            v if !v.is_empty() => v,
            _ => "UTC".to_owned(),
        }
    } else {
        tz.clone()
    };
    // GNU's as.POSIXct.default for NULL (`as.POSIXct({})` / `as.POSIXct(NULL)`):
    // returns `.POSIXct(integer(0), tz)` (integer storage mode since R 4.5).
    if operands[0] == ValueId::NIL || matches!(heap.object(operands[0]), Some(RObject::Nil)) {
        let value = heap.alloc(RObject::Integer(Vec::new()));
        let class = heap.alloc(RObject::String(vec![
            interner.intern_string("POSIXct"),
            interner.intern_string("POSIXt"),
        ]));
        let with_class =
            copy_with_attrib(heap, interner, value, "class", class).map_err(RSignal::from)?;
        return if tz_explicit {
            let tzone = heap.alloc(RObject::String(vec![interner.intern_string(&tz)]));
            copy_with_attrib(heap, interner, with_class, "tzone", tzone).map_err(RSignal::from)
        } else {
            Ok(with_class)
        };
    }
    // GNU's as.POSIXct.numeric preserves integer storage mode when input is
    // an unclassed integer vector (e.g., `as.POSIXct(-1:1)`).
    if !is_date_classed(heap, interner, operands[0])
        && let Some(RObject::Integer(values)) = heap.object(operands[0]).cloned()
    {
        let mut value = heap.alloc(RObject::Integer(values));
        if let Some(elem_names) = get_attrib(heap, interner, operands[0], "names") {
            value = copy_with_attrib(heap, interner, value, "names", elem_names)
                .map_err(RSignal::from)?;
        }
        let class = heap.alloc(RObject::String(vec![
            interner.intern_string("POSIXct"),
            interner.intern_string("POSIXt"),
        ]));
        let tzone = heap.alloc(RObject::String(vec![interner.intern_string(&tz)]));
        let with_class =
            copy_with_attrib(heap, interner, value, "class", class).map_err(RSignal::from)?;
        return copy_with_attrib(heap, interner, with_class, "tzone", tzone).map_err(RSignal::from);
    }
    // POSIXlt input converts through the broken-down components exactly
    // as mktime arranges: unbalanced components recycle, out-of-range
    // civil fields normalize, and the explicit or inherited tz argument
    // governs the seasonal reading.
    let posixlt_seconds: Option<Vec<f64>> =
        if matches!(heap.object(operands[0]), Some(RObject::List(_))) {
            posixlt_to_epochs_in_zone(heap, interner, operands[0], &conv_zone)?
        } else {
            None
        };
    let out: Vec<f64> = if let Some(converted) = posixlt_seconds {
        converted
    } else {
        match heap.object(operands[0]) {
            Some(RObject::String(values)) => {
                let inputs: Vec<String> = values
                    .iter()
                    .map(|v| interner.string_text(*v).to_owned())
                    .collect();
                let zone = conv_zone.clone();
                let rows = parse_posix_character(&inputs, &zone)?;
                rows.iter()
                    .map(|row| {
                        if !row.sec.is_finite() {
                            row.sec
                        } else {
                            let days = r_core::civil::days_from_civil(
                                row.year + 1900,
                                row.mon as u32 + 1,
                                row.mday as u32,
                            );
                            let local = days as f64 * 86400.0
                                + row.hour as f64 * 3600.0
                                + row.min as f64 * 60.0
                                + row.sec;
                            local - crate::strptime::tz_offset_for_local(&zone, local)
                        }
                    })
                    .collect()
            }
            Some(RObject::Real(values)) => values.clone(),
            Some(RObject::Integer(values)) => values
                .iter()
                .map(|&v| {
                    if v == r_core::object::NA_INTEGER {
                        f64::from_bits(r_core::object::NA_REAL_BITS)
                    } else {
                        v as f64
                    }
                })
                .collect(),
            Some(RObject::Logical(values)) => {
                if values.iter().any(|&v| v != r_core::object::NA_INTEGER) {
                    return Err(EvalError::TypeError(
                        "do not know how to convert to class \"POSIXct\"",
                    )
                    .into());
                }
                vec![f64::from_bits(r_core::object::NA_REAL_BITS); values.len()]
            }
            Some(RObject::Nil) => {
                let value = heap.alloc(RObject::Integer(Vec::new()));
                let class = heap.alloc(RObject::String(vec![
                    interner.intern_string("POSIXct"),
                    interner.intern_string("POSIXt"),
                ]));
                let with_class = copy_with_attrib(heap, interner, value, "class", class)
                    .map_err(RSignal::from)?;
                if tz_explicit {
                    let tzone = heap.alloc(RObject::String(vec![interner.intern_string(&tz)]));
                    return copy_with_attrib(heap, interner, with_class, "tzone", tzone)
                        .map_err(RSignal::from);
                }
                return Ok(with_class);
            }
            _ => Vec::new(),
        }
    };
    // Date-classed input carries days — as.POSIXct scales into
    // seconds at midnight exactly as GNU.
    let out: Vec<f64> = if is_date_classed(heap, interner, operands[0]) {
        out.iter()
            .map(|&d| if d.is_nan() { d } else { d * 86400.0 })
            .collect()
    } else {
        out
    };
    let out_len = out.len();
    let mut value = heap.alloc(RObject::Real(out));
    // Names ride the conversion exactly as GNU's lattice arranges
    // — POSIXlt input carrying its year-component names onto
    // the instant vector (padded with NA_character_ when shorter
    // than the recycled POSIXlt length, matching setAttrib(names)),
    // plain input keeping its own.
    if let Some(RObject::List(fields)) = heap.object(operands[0]).cloned() {
        let names_attr = get_attrib(heap, interner, operands[0], "names").unwrap_or(ValueId::NIL);
        let comp_names: Vec<String> = match heap.object(names_attr) {
            Some(RObject::String(vals)) => vals
                .iter()
                .map(|v| interner.string_text(*v).to_string())
                .collect(),
            _ => Vec::new(),
        };
        if let Some(si) = comp_names.iter().position(|n| n == "year")
            && let Some(elem_names) = get_attrib(heap, interner, fields[si], "names")
        {
            let fitted_names =
                if let Some(RObject::String(mut nms)) = heap.object(elem_names).cloned() {
                    if nms.len() < out_len {
                        let na_str = interner.intern_string("\0NA");
                        nms.resize(out_len, na_str);
                        heap.alloc(RObject::String(nms))
                    } else {
                        elem_names
                    }
                } else {
                    elem_names
                };
            value = copy_with_attrib(heap, interner, value, "names", fitted_names)
                .map_err(RSignal::from)?;
        }
    } else if let Some(elem_names) = get_attrib(heap, interner, operands[0], "names") {
        value =
            copy_with_attrib(heap, interner, value, "names", elem_names).map_err(RSignal::from)?;
    }
    let class = heap.alloc(RObject::String(vec![
        interner.intern_string("POSIXct"),
        interner.intern_string("POSIXt"),
    ]));
    let tzone = heap.alloc(RObject::String(vec![interner.intern_string(&tz)]));
    let with_class =
        copy_with_attrib(heap, interner, value, "class", class).map_err(RSignal::from)?;
    copy_with_attrib(heap, interner, with_class, "tzone", tzone).map_err(RSignal::from)
}

/// GNU's unCfillPOSIXlt primitive exactly as datetime.c's balancePOSIXlt
/// fill-only unclassed arrangement arranges: an object whose balanced
/// attribute already marks it balanced or filled answers the classless
/// copy verbatim; the unset lattice recycles every component to the
/// lattice length modularly — the year component's names recycling with
/// it — answering the unclassed list carrying the filled NA balanced mark.
pub fn uncfill_posixlt_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let x = operands[0];
    // GNU's balanced tri-state exactly: TRUE marks the balanced lattice,
    // NA the already-filled one, an absent attribute the unset lattice
    // the fill path serves.
    let balanced_state =
        get_attrib(heap, interner, x, "balanced").and_then(|id| match heap.object(id) {
            Some(RObject::Logical(v)) if !v.is_empty() => Some(v[0]),
            _ => None,
        });
    if let Some(state) = balanced_state
        && (state == r_core::object::NA_INTEGER || state != 0)
    {
        return copy_with_attrib(heap, interner, x, "class", ValueId::NIL).map_err(RSignal::from);
    }
    // GNU validates the inheritance only once the fill path engages
    // exactly as the fast returns precede the check arrange.
    if !is_posixlt_classed(heap, interner, x) {
        return Err(EvalError::Condition("'x' is not a \"POSIXlt\"".to_string()).into());
    }
    let fields = match heap.object(x) {
        Some(RObject::List(f)) => f.clone(),
        _ => return Err(EvalError::Condition("'x' is not a \"POSIXlt\"".to_string()).into()),
    };
    let component_length = |heap: &Heap, value: ValueId| -> usize {
        match heap.object(value) {
            Some(RObject::Logical(v)) => v.len(),
            Some(RObject::Integer(v)) => v.len(),
            Some(RObject::Real(v)) => v.len(),
            Some(RObject::Complex(v)) => v.len(),
            Some(RObject::String(v)) => v.len(),
            Some(RObject::Raw(v)) => v.len(),
            Some(RObject::List(v)) => v.len(),
            _ => 0,
        }
    };
    let nlens: Vec<usize> = fields
        .iter()
        .map(|&field| component_length(heap, field))
        .collect();
    let n = nlens.iter().copied().max().unwrap_or(0);
    let need_fill = nlens.iter().any(|&len| len != n);
    let na_logical = heap.alloc(RObject::Logical(vec![r_core::object::NA_INTEGER]));
    let mark_filled = |heap: &mut Heap,
                       interner: &mut SymbolInterner,
                       value: ValueId|
     -> Result<ValueId, RSignal> {
        let filled = copy_with_attrib(heap, interner, value, "balanced", na_logical)
            .map_err(RSignal::from)?;
        copy_with_attrib(heap, interner, filled, "class", ValueId::NIL).map_err(RSignal::from)
    };
    if !need_fill {
        // GNU's already-filled fast path exactly: the copy carries the
        // filled mark without any component recycling.
        return mark_filled(heap, interner, x);
    }
    if n > 0 {
        for (index, &len) in nlens.iter().enumerate() {
            if len == 0 {
                return Err(EvalError::Condition(format!(
                    "zero-length component [[{}]] in non-empty \"POSIXlt\" structure",
                    index + 1
                ))
                .into());
            }
        }
    }
    // Recycle every component to the lattice length exactly as GNU's
    // modular fill arranges — each extended slot reading its source
    // round-robin. Types ride through untouched exactly as the component
    // lattice arranges them.
    let mut recycled: Vec<ValueId> = Vec::with_capacity(fields.len());
    for (index, &field) in fields.iter().enumerate() {
        let len = nlens[index];
        if len == n {
            recycled.push(field);
            continue;
        }
        let new_field = match heap.object(field).cloned() {
            Some(RObject::Real(v)) => {
                let out: Vec<f64> = (0..n).map(|j| v[j % len]).collect();
                heap.alloc(RObject::Real(out))
            }
            Some(RObject::Integer(v)) => {
                let out: Vec<i32> = (0..n).map(|j| v[j % len]).collect();
                heap.alloc(RObject::Integer(out))
            }
            Some(RObject::Logical(v)) => {
                let out: Vec<i32> = (0..n).map(|j| v[j % len]).collect();
                heap.alloc(RObject::Logical(out))
            }
            Some(RObject::String(v)) => {
                let out: Vec<_> = (0..n).map(|j| v[j % len]).collect();
                heap.alloc(RObject::String(out))
            }
            Some(RObject::Complex(v)) => {
                let out: Vec<_> = (0..n).map(|j| v[j % len]).collect();
                heap.alloc(RObject::Complex(out))
            }
            Some(RObject::Raw(v)) => {
                let out: Vec<u8> = (0..n).map(|j| v[j % len]).collect();
                heap.alloc(RObject::Raw(out))
            }
            _ => field,
        };
        // GNU's year-names recycling exactly as the fill arranges: the
        // time-point names riding the year component recycle modularly
        // alongside it. The index lattice is positional exactly as the
        // component order arranges.
        let new_field = if index == 5
            && let Some(names_id) = get_attrib(heap, interner, field, "names")
            && let Some(RObject::String(nms)) = heap.object(names_id).cloned()
            && !nms.is_empty()
        {
            let recycled_names: Vec<_> = (0..n).map(|j| nms[j % nms.len()]).collect();
            let names_obj = heap.alloc(RObject::String(recycled_names));
            copy_with_attrib(heap, interner, new_field, "names", names_obj)
                .map_err(RSignal::from)?
        } else {
            new_field
        };
        recycled.push(new_field);
    }
    let assembled = heap.alloc(RObject::List(recycled));
    // The attribute lattice rides verbatim exactly as GNU's duplicate
    // arranges — names, tzone and the rest copying before the balanced
    // mark and class strip adjust.
    if let Some(chain) = heap.get(x).map(|slot| slot.attrib)
        && let Some(slot) = heap.get_mut(assembled)
    {
        slot.attrib = chain;
    }
    mark_filled(heap, interner, assembled)
}
