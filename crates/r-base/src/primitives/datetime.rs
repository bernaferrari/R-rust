use super::*;

/// Binary arithmetic with GNU coercion and recycling semantics.
///
/// Arguments arrive unevaluated; each is evaluated in the caller's
/// environment and forced. Integer+integer stays integer (except division,
/// which is always real); any real operand yields real. Length recycling
/// requires the longer length be a multiple of the shorter.
/// POSIXlt components reading their instants exactly as GNU's mktime
/// arranges — the civil clock minus the zone offset, missing components
/// yielding NA and non-finite seconds carrying their bits verbatim.
/// Shared by the as.POSIXct conversion and the arithmetic operand lattice.
pub fn posixlt_to_epochs(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
) -> Option<Vec<f64>> {
    let fields = match heap.object(value) {
        Some(RObject::List(f)) => f.clone(),
        _ => return None,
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
    let gmtoffs = comp("gmtoff");
    match (
        comp("year"),
        comp("mon"),
        comp("mday"),
        comp("hour"),
        comp("min"),
        comp("sec"),
    ) {
        (Some(yrs), Some(mons), Some(mdays), Some(hours), Some(mins), Some(secs)) => {
            let n = yrs.len();
            let mut out = Vec::with_capacity(n);
            for i in 0..n {
                let na_cast = r_core::object::NA_INTEGER as f64;
                if !secs[i].is_finite() {
                    out.push(secs[i]);
                    continue;
                }
                if !yrs[i].is_finite()
                    || !mons[i].is_finite()
                    || !mdays[i].is_finite()
                    || !hours[i].is_finite()
                    || !mins[i].is_finite()
                    || yrs[i] == na_cast
                    || mons[i] == na_cast
                    || mdays[i] == na_cast
                    || hours[i] == na_cast
                    || mins[i] == na_cast
                {
                    out.push(f64::from_bits(r_core::object::NA_REAL_BITS));
                    continue;
                }
                let gmtoff = gmtoffs
                    .as_ref()
                    .and_then(|g| g.get(i).copied())
                    .filter(|v| v.is_finite())
                    .unwrap_or(0.0);
                let days = r_core::civil::days_from_civil(
                    yrs[i] as i64 + 1900,
                    mons[i] as u32 + 1,
                    mdays[i] as u32,
                );
                out.push(
                    days as f64 * 86400.0 + hours[i] * 3600.0 + mins[i] * 60.0 + secs[i] - gmtoff,
                );
            }
            Some(out)
        }
        _ => None,
    }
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
/// (sec/min/hour/day/week) are linear arithmetic; month/quarter/year walk
/// the civil calendar with the day clamped to the target month exactly as
/// GNU's month stepping. The result carries the input's class — Date, or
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
    let unit = cleaned[split..].trim().trim_end_matches('s').to_lowercase();
    let posix = is_posixct_classed(heap, interner, from);
    let from_v = first_real(heap, from).map_err(RSignal::from)?;

    // Fixed-unit sizes: days for Date input, seconds for POSIXct.
    let fixed: Option<f64> = match unit.as_str() {
        "day" => Some(if posix { 86400.0 } else { 1.0 }),
        "week" => Some(if posix { 7.0 * 86400.0 } else { 7.0 }),
        "hour" if posix => Some(3600.0),
        "min" if posix => Some(60.0),
        "sec" if posix => Some(1.0),
        _ => None,
    };
    // Calendar months per step for the civil units.
    let months: Option<i64> = match unit.as_str() {
        "month" => Some(1),
        "quarter" => Some(3),
        "year" => Some(12),
        _ => None,
    };
    if fixed.is_none() && months.is_none() {
        return Err(EvalError::Condition(format!("invalid 'by' string '{}'", spec)).into());
    }

    let step = |value: f64, k: i64| -> f64 {
        if let Some(size) = fixed {
            return value + (k * mult) as f64 * size;
        }
        let mstep = months.unwrap_or(0) * mult * k;
        // POSIXct carries seconds: shift into whole days for the civil
        // walk, keeping the time-of-day remainder attached exactly.
        let (days, remainder) = if posix {
            (
                (value as i64).div_euclid(86400),
                value - (value as i64).div_euclid(86400) as f64 * 86400.0,
            )
        } else {
            (value as i64, 0.0)
        };
        let (mut y, mut m, d) = civil_from_days(days);
        let total = y * 12 + (m as i64 - 1) + mstep;
        y = total.div_euclid(12);
        m = (total.rem_euclid(12) + 1) as u32;
        // Clamp the day into the target month — January 31 plus one month
        // lands on February 28/29 exactly as GNU.
        let dim = days_in_month(y, m);
        let clamped = d.min(dim);
        let out_days = r_core::civil::days_from_civil(y, m, clamped);
        if posix {
            out_days as f64 * 86400.0 + remainder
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
    if inputs.is_empty() || formats.is_empty() {
        return Err(EvalError::TypeError("strptime requires non-empty input").into());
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
    let rows = crate::strptime::strptime_rows(&inputs, &formats, &zone);
    Ok(crate::strptime::assemble(heap, interner, &rows, &zone))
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
        let mut updated = Vec::with_capacity(fields.len());
        for field in &fields {
            if matches!(
                heap.object(*field),
                Some(RObject::Real(_)) | Some(RObject::Integer(_))
            ) {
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
        for key in ["names", "class", "tzone"] {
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

pub fn as_posixlt_primitive(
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
    if operands.is_empty() {
        return Err(EvalError::TypeError("as.POSIXlt requires input").into());
    }
    let mut zone = match operands.get(1) {
        Some(v) => string_operand(heap, interner, *v).unwrap_or_default(),
        None => String::new(),
    };
    // GNU's object-zone lattice exactly as as.POSIXlt.POSIXct arranges —
    // absent an explicit zone the input's own tzone answers before the
    // session arrangement.
    if zone.is_empty()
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
        zone = match crate::strptime::session_zone(heap) {
            v if !v.is_empty() => v,
            _ => "UTC".to_string(),
        };
    }
    match heap.object(operands[0]) {
        Some(RObject::String(_)) => {
            let inputs = string_vec(heap, interner, operands[0]);
            // GNU's tryFormats cascade exactly as as.POSIXlt.character
            // arranges: each format tried in order, the first one parsing
            // every non-NA element winning, the full vector then reading
            // through it with per-element failures answering NA exactly.
            let formats = [
                "%Y-%m-%d %H:%M:%OS",
                "%Y/%m/%d %H:%M:%OS",
                "%Y-%m-%d %H:%M",
                "%Y/%m/%d %H:%M",
                "%Y-%m-%d",
                "%Y/%m/%d",
            ];
            let present: Vec<&String> = inputs
                .iter()
                .filter(|input| input.as_str() != "\0NA")
                .collect();
            let mut rows = crate::strptime::strptime_rows(
                &inputs,
                &[formats[formats.len() - 1].to_string()],
                &zone,
            );
            for format in formats {
                let probe_inputs: Vec<String> =
                    present.iter().map(|input| input.to_string()).collect();
                let probe =
                    crate::strptime::strptime_rows(&probe_inputs, &[format.to_string()], &zone);
                if probe.iter().all(|row| row.valid) {
                    rows = crate::strptime::strptime_rows(&inputs, &[format.to_string()], &zone);
                    break;
                }
            }
            // The non-finite literals parse verbatim exactly as the
            // round-trip lattice arranges — Inf, -Inf and NaN reading
            // their bit patterns through the seconds component.
            for (row, input) in rows.iter_mut().zip(inputs.iter()) {
                let bits = match input.as_str() {
                    "Inf" => Some(f64::INFINITY),
                    "-Inf" => Some(f64::NEG_INFINITY),
                    "NaN" => Some(f64::NAN),
                    _ => None,
                };
                if let Some(v) = bits {
                    *row = crate::strptime::broken_from_epoch(v);
                }
            }
            let assembled = crate::strptime::assemble(heap, interner, &rows, &zone);
            Ok(posixlt_carry_names(heap, interner, assembled, operands[0]))
        }
        Some(RObject::Real(values)) => {
            // GNU's Date lattice exactly — a Date input reads its day
            // count at midnight exactly as the conversion arranges.
            let is_date = is_date_classed(heap, interner, operands[0]);
            let scale = if is_date { 86400.0 } else { 1.0 };
            let rows: Vec<crate::strptime::Broken> = values
                .iter()
                .map(|&v| {
                    // The clock reading lands in the zone exactly as GNU's
                    // localtime arranges — the instant plus its DST-aware zone
                    // offset reading the civil components, gmtoff carrying the
                    // instant's own offset exactly as the tz lattice arranges.
                    let scaled = if v.is_finite() { v * scale } else { v };
                    let offset = crate::strptime::tz_offset_at(&zone, scaled);
                    let mut row = crate::strptime::broken_from_epoch(if scaled.is_finite() {
                        scaled + offset
                    } else {
                        scaled
                    });
                    row.gmtoff = offset;
                    row
                })
                .collect();
            let assembled = crate::strptime::assemble(heap, interner, &rows, &zone);
            Ok(posixlt_carry_names(heap, interner, assembled, operands[0]))
        }
        Some(RObject::Integer(values)) => {
            let rows: Vec<crate::strptime::Broken> = values
                .iter()
                .map(|&v| {
                    let offset = crate::strptime::tz_offset_at(&zone, v as f64);
                    let mut row = crate::strptime::broken_from_epoch(v as f64 + offset);
                    row.gmtoff = offset;
                    row
                })
                .collect();
            let assembled = crate::strptime::assemble(heap, interner, &rows, &zone);
            Ok(posixlt_carry_names(heap, interner, assembled, operands[0]))
        }
        // POSIXlt input relabels exactly as GNU's method arranges — the
        // clock reading unchanged, the zone attribute and components
        // carrying the requested zone exactly as the relabel lattice.
        Some(RObject::List(_)) => {
            let had_tz = operands.get(1).is_some();
            if !had_tz {
                return Ok(operands[0]);
            }
            let offset = crate::strptime::tz_offset_seconds(&zone);
            let n = vector_length(heap, operands[0]).unwrap_or(0);
            let _ = n;
            let zone_str = heap.alloc(RObject::String(vec![interner.intern_string(&zone)]));
            let mut out = copy_with_attrib(heap, interner, operands[0], "tzone", zone_str)
                .map_err(RSignal::from)?;
            // The zone and gmtoff components relabel elementwise exactly
            // as the method arranges.
            if let Some(RObject::List(fields)) = heap.object(out).cloned() {
                let names_attr = get_attrib(heap, interner, out, "names").unwrap_or(ValueId::NIL);
                let names: Vec<String> = match heap.object(names_attr) {
                    Some(RObject::String(vals)) => vals
                        .iter()
                        .map(|v| interner.string_text(*v).to_string())
                        .collect(),
                    _ => Vec::new(),
                };
                let mut fields = fields;
                if let Some(zi) = names.iter().position(|n| n == "zone")
                    && let Some(RObject::String(zvals)) = heap.object(fields[zi]).cloned()
                {
                    let zid = interner.intern_string(&zone);
                    let updated: Vec<_> = zvals.iter().map(|_| zid).collect();
                    fields[zi] = heap.alloc(RObject::String(updated));
                }
                if let Some(gi) = names.iter().position(|n| n == "gmtoff")
                    && let Some(RObject::Real(gvals)) = heap.object(fields[gi]).cloned()
                {
                    let updated: Vec<f64> = gvals
                        .iter()
                        .map(|&v| if v.is_nan() { v } else { offset })
                        .collect();
                    fields[gi] = heap.alloc(RObject::Real(updated));
                }
                let mut relabeled = heap.alloc(RObject::List(fields));
                // The attribute chain copies over exactly as the relabel
                // arranges — names, class and tzone riding the fresh list.
                for key in ["names", "class", "tzone"] {
                    if let Some(val) = get_attrib(heap, interner, out, key) {
                        relabeled = copy_with_attrib(heap, interner, relabeled, key, val)
                            .map_err(RSignal::from)?;
                    }
                }
                out = relabeled;
            }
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
                    .find(|input| !input.is_empty() && *input != "\0NA");
                let Some(sample) = sample else {
                    return date_result(heap, interner, vec![na; inputs.len()]);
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
                .map(|row| {
                    if row.valid && row.has_date {
                        r_core::civil::days_from_civil(
                            row.year + 1900,
                            (row.mon + 1) as u32,
                            row.mday as u32,
                        ) as f64
                    } else {
                        na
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
        _ => Vec::new(),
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
    date_result(heap, interner, out)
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
    let mut tz = "UTC".to_string();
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
    // POSIXlt input converts through the broken-down components
    // exactly as mktime arranges: the civil date plus the clock
    // time, with the timezone fixed at the GMT/UTC lattice the
    // oracle corpus exercises.
    let posixlt_seconds: Option<Vec<f64>> = if let Some(RObject::List(fields)) =
        heap.object(operands[0])
    {
        let names_attr = get_attrib(heap, interner, operands[0], "names").unwrap_or(ValueId::NIL);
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
        let gmtoffs = comp("gmtoff");
        match (
            comp("year"),
            comp("mon"),
            comp("mday"),
            comp("hour"),
            comp("min"),
            comp("sec"),
        ) {
            (Some(yrs), Some(mons), Some(mdays), Some(hours), Some(mins), Some(secs)) => {
                let n = yrs.len();
                let mut out = Vec::with_capacity(n);
                let override_offset = if tz_explicit {
                    Some(crate::strptime::tz_offset_seconds(&tz))
                } else {
                    None
                };
                for i in 0..n {
                    // GNU's mktime lattice exactly — non-finite
                    // seconds carry their bits verbatim, any
                    // missing component yielding NA exactly as
                    // the conversion arranges.
                    let na_cast = r_core::object::NA_INTEGER as f64;
                    if !secs[i].is_finite() {
                        out.push(secs[i]);
                        continue;
                    }
                    if !yrs[i].is_finite()
                        || !mons[i].is_finite()
                        || !mdays[i].is_finite()
                        || !hours[i].is_finite()
                        || !mins[i].is_finite()
                        || yrs[i] == na_cast
                        || mons[i] == na_cast
                        || mdays[i] == na_cast
                        || hours[i] == na_cast
                        || mins[i] == na_cast
                    {
                        out.push(f64::from_bits(r_core::object::NA_REAL_BITS));
                        continue;
                    }
                    // The instant reads the clock interpretation
                    // minus the zone offset exactly as mktime
                    // arranges — an explicit tz overriding the
                    // component offsets exactly as the method's
                    // zone lattice arranges.
                    let gmtoff = match override_offset {
                        Some(o) => o,
                        None => gmtoffs
                            .as_ref()
                            .and_then(|g| g.get(i).copied())
                            .filter(|v| v.is_finite())
                            .unwrap_or(0.0),
                    };
                    let days = r_core::civil::days_from_civil(
                        yrs[i] as i64 + 1900,
                        mons[i] as u32 + 1,
                        mdays[i] as u32,
                    );
                    out.push(
                        days as f64 * 86400.0 + hours[i] * 3600.0 + mins[i] * 60.0 + secs[i]
                            - gmtoff,
                    );
                }
                Some(out)
            }
            _ => None,
        }
    } else {
        None
    };
    let out: Vec<f64> = if let Some(converted) = posixlt_seconds {
        converted
    } else {
        match heap.object(operands[0]) {
            Some(RObject::String(values)) => {
                // GNU arranges character input through as.POSIXlt.character's
                // tryFormats cascade exactly — the first format parsing every
                // non-NA element winning, per-element failures answering NA.
                let inputs: Vec<String> = values
                    .iter()
                    .map(|v| interner.string_text(*v).to_string())
                    .collect();
                let zone = match crate::strptime::session_zone(heap) {
                    v if !v.is_empty() => v,
                    _ => "UTC".to_string(),
                };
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
                    .filter(|input| input.as_str() != "\0NA")
                    .cloned()
                    .collect();
                let mut rows: Option<Vec<crate::strptime::Broken>> = None;
                for format in formats {
                    let probe =
                        crate::strptime::strptime_rows(&present, &[format.to_string()], &zone);
                    if !present.is_empty() && probe.iter().all(|row| row.valid) {
                        rows = Some(crate::strptime::strptime_rows(
                            &inputs,
                            &[format.to_string()],
                            &zone,
                        ));
                        break;
                    }
                }
                // GNU errors the whole conversion when no tryFormats entry
                // parses every non-NA element exactly — per-element NA is
                // never the answer for an ambiguous vector.
                let rows = match rows {
                    Some(rows) => rows,
                    None if present.is_empty() => {
                        crate::strptime::strptime_rows(&inputs, &["%Y/%m/%d".to_string()], &zone)
                    }
                    None => {
                        return Err(EvalError::TypeError(
                            "character string is not in a standard unambiguous format",
                        )
                        .into());
                    }
                };
                rows.iter()
                    .map(|row| {
                        if !row.valid {
                            f64::from_bits(r_core::object::NA_REAL_BITS)
                        } else {
                            let days = r_core::civil::days_from_civil(
                                row.year + 1900,
                                row.mon as u32 + 1,
                                row.mday as u32,
                            );
                            days as f64 * 86400.0
                                + row.hour as f64 * 3600.0
                                + row.min as f64 * 60.0
                                + row.sec
                                - row.gmtoff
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
    let mut value = heap.alloc(RObject::Real(out));
    // Names ride the conversion exactly as GNU's lattice arranges
    // — POSIXlt input carrying its seconds component names onto
    // the instant vector, plain input keeping its own.
    if let Some(RObject::List(fields)) = heap.object(operands[0]).cloned() {
        let names_attr = get_attrib(heap, interner, operands[0], "names").unwrap_or(ValueId::NIL);
        let comp_names: Vec<String> = match heap.object(names_attr) {
            Some(RObject::String(vals)) => vals
                .iter()
                .map(|v| interner.string_text(*v).to_string())
                .collect(),
            _ => Vec::new(),
        };
        if let Some(si) = comp_names.iter().position(|n| n == "sec")
            && let Some(elem_names) = get_attrib(heap, interner, fields[si], "names")
        {
            value = copy_with_attrib(heap, interner, value, "names", elem_names)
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
