//! Random-state, sampling, and vectorized random-variate generation — GNU's
//! RNGkind/set.seed lattice plus the stats package's sampling and r* wrappers.

use r_core::attrib::{get_attrib, string_vec};
use r_core::eval::{EvalError, EvalResult, RSignal};
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;
use r_core::prim::{copy_with_attrib, eval_matched_args, reals_of_value, vector_length};

/// GNU's weighted sampling exactly as random.c: FixupProb validation and
/// normalization, then ProbSampleReplace (descending heapsort cumulative
/// scan) or walker_ProbSampleReplace (alias method beyond 200 dense
/// categories) with replacement, ProbSampleNoReplace (totalmass depletion)
/// without. The draw sequence consumes the heap stream exactly as GNU.
pub fn weighted_sample_indices_pure(
    heap: &mut Heap,
    probs: &[f64],
    size: usize,
    replace: bool,
) -> Result<Vec<usize>, RSignal> {
    let n = probs.len();
    let mut p = probs.to_vec();
    // FixupProb exactly: validation order NA then negative then positive
    // count, normalization to sum one.
    let mut sum = 0.0;
    let mut npos = 0usize;
    for value in p.iter() {
        if !value.is_finite() {
            return Err(RSignal::Error(EvalError::Condition(
                "NA in probability vector".to_string(),
            )));
        }
        if *value < 0.0 {
            return Err(RSignal::Error(EvalError::Condition(
                "negative probability".to_string(),
            )));
        }
        if *value > 0.0 {
            npos += 1;
            sum += *value;
        }
    }
    if npos == 0 || (!replace && size > npos) {
        return Err(RSignal::Error(EvalError::Condition(
            "too few positive probabilities".to_string(),
        )));
    }
    for value in p.iter_mut() {
        *value /= sum;
    }
    let ans: Vec<usize> = if replace {
        let nc = p.iter().filter(|&&pi| n as f64 * pi > 0.1).count();
        if nc > 200 {
            walker_sample_pure(heap, &mut p, size)
        } else {
            // ProbSampleReplace exactly: descending heapsort with the
            // permutation carried, cumulative in place, linear scan.
            let mut perm: Vec<i32> = (1..=n as i32).collect();
            r_core::support::sort::revsort_with_perm(&mut p, &mut perm, n);
            for i in 1..n {
                p[i] += p[i - 1];
            }
            let nm1 = n.saturating_sub(1);
            let mut out = Vec::with_capacity(size);
            for _ in 0..size {
                let r_u = heap.rng.unif();
                let mut j = nm1;
                #[allow(clippy::needless_range_loop)]
                // multi-array index arithmetic is the algorithm
                for jj in 0..nm1 {
                    if r_u <= p[jj] {
                        j = jj;
                        break;
                    }
                }
                out.push((perm[j] - 1).max(0) as usize);
            }
            out
        }
    } else {
        // ProbSampleNoReplace exactly: descending heapsort, totalmass
        // depletion with the p/perm shift-down compaction.
        let mut perm: Vec<i32> = (1..=n as i32).collect();
        r_core::support::sort::revsort_with_perm(&mut p, &mut perm, n);
        let mut totalmass = 1.0_f64;
        let mut out = Vec::with_capacity(size);
        for i in 0..size {
            let r_t = totalmass * heap.rng.unif();
            let mut mass = 0.0;
            let mut j = n - 1 - i;
            #[allow(clippy::needless_range_loop)] // multi-array index arithmetic is the algorithm
            for jj in 0..j {
                mass += p[jj];
                if r_t <= mass {
                    j = jj;
                    break;
                }
            }
            out.push((perm[j] - 1).max(0) as usize);
            totalmass -= p[j];
            for k in j..(n - 1 - i) {
                p[k] = p[k + 1];
                perm[k] = perm[k + 1];
            }
        }
        out
    };
    Ok(ans)
}

/// GNU's RNGkind: query and set the generator, normal, sample and
/// binomial kinds exactly as trunk RNG.c. Explicit kind arguments
/// validate against the supported table — anything else is an error,
/// never silent acceptance. Supplying the uniform kind reseeds through
/// one uniform of the outgoing stream exactly as upstream, even when the
/// kind is unchanged. Returns the PRIOR quadruple invisibly exactly as GNU.
/// GNU's RNG tables exactly as base RNG.R — the pmatch lattice these
/// close over is the user-facing contract.
const RNG_KINDS: [&str; 9] = [
    "Wichmann-Hill",
    "Marsaglia-Multicarry",
    "Super-Duper",
    "Mersenne-Twister",
    "Knuth-TAOCP",
    "user-supplied",
    "Knuth-TAOCP-2002",
    "L'Ecuyer-CMRG",
    "default",
];
const RNG_NKINDS: [&str; 7] = [
    "Buggy Kinderman-Ramage",
    "Ahrens-Dieter",
    "Box-Muller",
    "user-supplied",
    "Inversion",
    "Kinderman-Ramage",
    "default",
];
const RNG_SKINDS: [&str; 3] = ["Rounding", "Rejection", "default"];
const RNG_BKINDS: [&str; 3] = ["Buggy BTPE", "BTPE", "default"];

/// pmatch exactly as GNU: exact matches win outright, otherwise the
/// unique prefix expansion — ambiguity and absence both answer NA.
fn pmatch_unique(text: &str, table: &[&str]) -> Option<usize> {
    for (i, entry) in table.iter().enumerate() {
        if *entry == text {
            return Some(i);
        }
    }
    let partial: Vec<usize> = table
        .iter()
        .enumerate()
        .filter(|(_, entry)| entry.starts_with(text))
        .map(|(i, _)| i)
        .collect();
    if partial.len() == 1 {
        Some(partial[0])
    } else {
        None
    }
}

/// The kind-argument triage exactly as GNU's wrappers arrange: absent
/// or NULL skips, character(0) skips for the leading kind only,
/// non-character or overlong errors before any matching runs.
enum KindArg {
    Absent,
    Value(String),
}

fn kind_arg(
    heap: &Heap,
    interner: &SymbolInterner,
    slot: Option<ValueId>,
    name: &str,
    leading: bool,
) -> Result<KindArg, RSignal> {
    let Some(v) = slot else {
        return Ok(KindArg::Absent);
    };
    if v == ValueId::NIL {
        return Ok(KindArg::Absent);
    }
    match heap.object(v) {
        Some(RObject::String(entries)) => {
            if entries.is_empty() {
                if leading {
                    return Ok(KindArg::Absent);
                }
                return Err(RSignal::Error(EvalError::Condition(format!(
                    "'{name}' must be a character string"
                ))));
            }
            if entries.len() > 1 {
                let message = if leading {
                    "'kind' must be a character string (RNG to be used).".to_string()
                } else {
                    format!("'{name}' must be a character string")
                };
                return Err(RSignal::Error(EvalError::Condition(message)));
            }
            Ok(KindArg::Value(interner.string_text(entries[0]).to_string()))
        }
        _ => {
            let message = if leading {
                "'kind' must be a character string (RNG to be used).".to_string()
            } else {
                format!("'{name}' must be a character string")
            };
            Err(RSignal::Error(EvalError::Condition(message)))
        }
    }
}

/// The shared kind-matching pass exactly as the wrappers arrange —
/// the match ordinal or GNU's error. `table` carries the user-facing
/// names; the trailing "default" maps to -1 exactly as the wrappers
/// translate before the internal call.
fn match_kind(text: &str, table: &[&str], name: &str, leading: bool) -> Result<i32, RSignal> {
    match pmatch_unique(text, table) {
        Some(i) => {
            if i == table.len() - 1 {
                Ok(-1)
            } else {
                Ok(i as i32)
            }
        }
        None => {
            let message = if leading {
                format!("'{text}' is not a valid abbreviation of an RNG")
            } else {
                format!("'NA' is not valid for '{name}'")
            };
            Err(RSignal::Error(EvalError::Condition(message)))
        }
    }
}

/// The setter lattice shared by RNGkind and set.seed exactly as GNU's
/// wrappers arrange — validation, the buggy-choice warnings, and the
/// flag updates. Returns whether any kind argument was supplied. The
/// kind itself applies through `apply_kind` since RNGkind reseeds
/// while set.seed initializes directly.
#[allow(clippy::too_many_arguments)]
fn apply_kind_args(
    heap: &mut Heap,
    // The kind strings arrive already extracted through kind_arg — the
    // interner rides the signature parallel with the wrappers unused.
    _interner: &mut SymbolInterner,
    kind: &KindArg,
    normal: &KindArg,
    sample: &KindArg,
    binom: &KindArg,
    warnings: &mut Vec<String>,
) -> Result<Option<i32>, RSignal> {
    let kind_ord = match kind {
        KindArg::Absent => None,
        KindArg::Value(text) => {
            let ord = match_kind(text, &RNG_KINDS, "kind", true)?;
            // Only Wichmann-Hill and Mersenne-Twister carry pure-world
            // implementations — the remaining valid abbreviations error
            // honestly rather than silently misgenerating.
            let resolved = if ord == -1 { 3 } else { ord };
            if resolved != 0 && resolved != 3 {
                return Err(RSignal::Error(EvalError::Condition(format!(
                    "'{text}' is not a valid RNG kind in this build"
                ))));
            }
            Some(ord)
        }
    };
    if let KindArg::Value(text) = normal {
        let ord = match_kind(text, &RNG_NKINDS, "normal.kind", false)?;
        let resolved = if ord == -1 { 4 } else { ord };
        if ord == 0 {
            warnings.push("buggy version of Kinderman-Ramage generator used".to_string());
        }
        if resolved != 4 {
            return Err(RSignal::Error(EvalError::Condition(format!(
                "'{text}' is not a valid normal kind in this build"
            ))));
        }
    }
    if let KindArg::Value(text) = sample {
        let ord = match_kind(text, &RNG_SKINDS, "sample.kind", false)?;
        let resolved = if ord == -1 { 1 } else { ord };
        if resolved == 0 {
            warnings.push("non-uniform 'Rounding' sampler used".to_string());
            heap.rng.sample_kind_rounding = true;
        } else {
            heap.rng.sample_kind_rounding = false;
        }
    }
    if let KindArg::Value(text) = binom {
        let ord = match_kind(text, &RNG_BKINDS, "binom.kind", false)?;
        let resolved = if ord == -1 { 1 } else { ord };
        if resolved == 0 {
            warnings.push("Buggy BTPE algorithm used for rbinom()".to_string());
            heap.math.btpe_buggy = true;
        } else {
            heap.math.btpe_buggy = false;
        }
    }
    Ok(kind_ord)
}

fn binom_kind_name(heap: &Heap) -> &'static str {
    if heap.math.btpe_buggy {
        "Buggy BTPE"
    } else {
        "BTPE"
    }
}

pub fn rngkind_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    use r_core::rng::RngKind;
    let slots = eval_matched_args(
        heap,
        interner,
        args,
        caller_env,
        &["kind", "normal.kind", "sample.kind", "binom.kind"],
    )?;
    // GetRNGstate first exactly as the internal — a user-assigned seed
    // lattice governs the reported kinds.
    import_random_seed(heap, interner, caller_env)?;
    let prior = [
        heap.rng.kind.name(),
        "Inversion",
        if heap.rng.sample_kind_rounding {
            "Rounding"
        } else {
            "Rejection"
        },
        binom_kind_name(heap),
    ];
    let kind = kind_arg(heap, interner, slots[0], "kind", true)?;
    let normal = kind_arg(heap, interner, slots[1], "normal.kind", false)?;
    let sample = kind_arg(heap, interner, slots[2], "sample.kind", false)?;
    let binom = kind_arg(heap, interner, slots[3], "binom.kind", false)?;
    let any_setter = matches!(kind, KindArg::Value(_))
        || matches!(normal, KindArg::Value(_))
        || matches!(sample, KindArg::Value(_))
        || matches!(binom, KindArg::Value(_));
    let mut warnings: Vec<String> = Vec::new();
    let kind_ord = apply_kind_args(
        heap,
        interner,
        &kind,
        &normal,
        &sample,
        &binom,
        &mut warnings,
    )?;
    if let Some(ord) = kind_ord {
        // The reseed draws one uniform from the outgoing stream and
        // scrambles it into the incoming kind exactly as RNG.c's
        // RNGkind — "default" resolving to the Mersenne-Twister — even
        // when the kind itself is unchanged.
        let new_kind = if ord == -1 {
            RngKind::MersenneTwister
        } else if ord == 0 {
            RngKind::WichmannHill
        } else {
            RngKind::MersenneTwister
        };
        let u = heap.rng.unif();
        heap.rng.kind = new_kind;
        heap.rng.set_seed((u * 4294967295.0) as i64);
    }
    if any_setter {
        sync_random_seed(heap, interner, caller_env);
    }
    // The wrapper's warnings fire after the internal exactly as GNU's
    // sequencing — the state change is visible to condition handlers.
    for text in warnings {
        r_math::error::warn_message_to(&text, &mut heap.math.warnings);
    }
    heap.eval.visible = !any_setter;
    let interned = prior.iter().map(|t| interner.intern_string(t)).collect();
    Ok(heap.alloc(RObject::String(interned)))
}

pub fn set_seed_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    use r_core::rng::RngKind;
    let slots = eval_matched_args(
        heap,
        interner,
        args,
        caller_env,
        &["seed", "kind", "normal.kind", "sample.kind", "binom.kind"],
    )?;
    let kind = kind_arg(heap, interner, slots[1], "kind", true)?;
    let normal = kind_arg(heap, interner, slots[2], "normal.kind", false)?;
    let sample = kind_arg(heap, interner, slots[3], "sample.kind", false)?;
    let binom = kind_arg(heap, interner, slots[4], "binom.kind", false)?;
    let mut warnings: Vec<String> = Vec::new();
    let kind_ord = apply_kind_args(
        heap,
        interner,
        &kind,
        &normal,
        &sample,
        &binom,
        &mut warnings,
    )?;
    if let Some(ord) = kind_ord {
        heap.rng.kind = if ord == -1 {
            RngKind::MersenneTwister
        } else if ord == 0 {
            RngKind::WichmannHill
        } else {
            RngKind::MersenneTwister
        };
    }
    // GNU's asInteger validation exactly — the coercion's NA, nonfinite
    // and out-of-range outcomes all error identically.
    let seed_valid: Option<i64> = slots[0].and_then(|v| match heap.object(v) {
        Some(RObject::Real(vals)) => vals.first().copied().and_then(|x| {
            if x.is_finite() && x.abs() <= 2147483647.0 && x.fract() == x.fract() {
                Some(x as i64)
            } else {
                None
            }
        }),
        Some(RObject::Integer(vals)) => vals
            .first()
            .copied()
            .and_then(|x| if x == i32::MIN { None } else { Some(x as i64) }),
        Some(RObject::Logical(vals)) => vals
            .first()
            .copied()
            .and_then(|x| if x == i32::MIN { None } else { Some(x as i64) }),
        _ => None,
    });
    let Some(seed) = seed_valid else {
        return Err(RSignal::Error(EvalError::Condition(
            "supplied seed is not a valid integer".to_string(),
        )));
    };
    heap.rng.set_seed(seed);
    sync_random_seed(heap, interner, caller_env);
    for text in warnings {
        r_math::error::warn_message_to(&text, &mut heap.math.warnings);
    }
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

/// walker_ProbSampleReplace exactly as random.c: the alias tables build
/// over q = n*p with the H/L cursors, the draw consuming one rejection
/// index plus one uniform per sample exactly as the rejection branch.
pub fn walker_sample_pure(heap: &mut Heap, p: &mut [f64], size: usize) -> Vec<usize> {
    let n = p.len();
    let mut a = vec![0i32; n];
    let mut hl = vec![0i32; n];
    let mut q = vec![0.0f64; n];
    let mut h = 0usize;
    let mut l = n;
    for i in 0..n {
        q[i] = p[i] * n as f64;
        if q[i] < 1.0 {
            hl[h] = i as i32;
            h += 1;
        } else {
            l -= 1;
            hl[l] = i as i32;
        }
    }
    if h > 0 && l < n {
        for k in 0..n.saturating_sub(1) {
            let i = hl[k] as usize;
            let j = hl[l] as usize;
            a[i] = j as i32;
            q[j] += q[i] - 1.0;
            if q[j] < 1.0 {
                l += 1;
            }
            if l >= n {
                break;
            }
        }
    }
    for (i, qi) in q.iter_mut().enumerate() {
        *qi += i as f64;
    }
    let mut out = Vec::with_capacity(size);
    for _ in 0..size {
        // GNU's sample.kind branch exactly: Rounding draws one uniform and
        // reuses its fractional part as the coin flip; Rejection draws the
        // index through the bit-assembly rejection path plus a second
        // uniform for the comparison.
        let (k, r_u) = if heap.rng.sample_kind_rounding {
            let r_u = heap.rng.unif() * n as f64;
            (r_u as usize, r_u)
        } else {
            let k = heap.rng.unif_index_rejection(n as f64) as usize;
            (k, k as f64 + heap.rng.unif())
        };
        out.push(if r_u < q[k] { k } else { a[k].max(0) as usize });
    }
    out
}

pub fn sample_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    int_form: bool,
) -> EvalResult {
    // GNU's formals exactly: x/n, size, replace, prob — named arguments
    // bind by name and positionals fill the gaps exactly as pmatch.
    let formal_names: &[&str] = if int_form {
        &["n", "size", "replace", "prob"]
    } else {
        &["x", "size", "replace", "prob"]
    };
    let slots = eval_matched_args(heap, interner, args, caller_env, formal_names)?;
    let mut positional: Vec<ValueId> = Vec::new();
    for slot in slots.iter().take(4) {
        match slot {
            Some(v) => positional.push(*v),
            None => break,
        }
    }
    if positional.is_empty() {
        return Ok(heap.alloc(RObject::Integer(Vec::new())));
    }
    import_random_seed(heap, interner, caller_env)?;
    // sample.int(n, size, replace): the population is 1:n.
    let (population, _pop_names): (Vec<i64>, Vec<String>) = if int_form {
        let n = match heap.object(positional[0]) {
            Some(RObject::Integer(vals)) | Some(RObject::Logical(vals)) => {
                vals.first().copied().unwrap_or(0) as i64
            }
            Some(RObject::Real(vals)) => vals.first().copied().unwrap_or(0.0) as i64,
            _ => 0,
        };
        ((1..=n.max(0)).collect(), Vec::new())
    } else {
        // sample(x, ...): a bare positive number means the population 1:x
        // exactly as GNU's numeric shortcut.
        match heap.object(positional[0]) {
            Some(RObject::Real(vals)) if vals.len() == 1 && vals[0] >= 1.0 => {
                ((1..=vals[0] as i64).collect(), Vec::new())
            }
            Some(RObject::Integer(vals)) if vals.len() == 1 && vals[0] >= 1 => {
                ((1..=vals[0] as i64).collect(), Vec::new())
            }
            _ => (Vec::new(), Vec::new()),
        }
    };
    let size = slots[1].and_then(|v| match heap.object(v) {
        Some(RObject::Integer(vals)) | Some(RObject::Logical(vals)) => {
            vals.first().copied().map(|x| x as usize)
        }
        Some(RObject::Real(vals)) => vals.first().copied().map(|x| x as usize),
        _ => None,
    });
    let replace = slots[2].map(|v| matches!(heap.object(v), Some(RObject::Logical(vals)) if vals.first().copied().unwrap_or(0) == 1)).unwrap_or(false);
    let probs: Vec<f64> = slots[3]
        .and_then(|v| match heap.object(v) {
            Some(RObject::Real(vals)) => Some(vals.clone()),
            Some(RObject::Integer(vals)) | Some(RObject::Logical(vals)) => {
                Some(vals.iter().map(|x| *x as f64).collect())
            }
            _ => None,
        })
        .unwrap_or_default();

    if !population.is_empty() {
        // Integer population path — sample.int and the numeric shortcut.
        let n = population.len();
        let k = size.unwrap_or(n);
        if !replace && k > n {
            return Err(RSignal::Error(EvalError::Condition(
                "cannot take a sample larger than the population when 'replace = FALSE'"
                    .to_string(),
            )));
        }
        // GNU's uniform branch exactly as random.c do_sample: independent
        // full-population draws when replacing (or a single draw), else
        // the Fisher-Yates copy-out loop pool[j] = pool[--remaining].
        if !probs.is_empty() {
            if probs.len() != n {
                return Err(RSignal::Error(EvalError::Condition(
                    "incorrect number of probabilities".to_string(),
                )));
            }
            let indices = weighted_sample_indices_pure(heap, probs.as_slice(), k, replace)?;
            sync_random_seed(heap, interner, caller_env);
            return Ok(heap.alloc(RObject::Integer(
                indices.iter().map(|i| population[*i] as i32).collect(),
            )));
        }
        let mut chosen: Vec<i64> = Vec::with_capacity(k);
        if replace || k < 2 {
            for _ in 0..k {
                let draw = r_core::rng::unif_index(heap, n as f64) as usize;
                chosen.push(population[draw.min(n - 1)]);
            }
        } else {
            let mut pool: Vec<usize> = (0..n).collect();
            let mut remaining = n;
            for _ in 0..k {
                let j = r_core::rng::unif_index(heap, remaining as f64) as usize;
                let j = j.min(remaining - 1);
                chosen.push(population[pool[j]]);
                remaining -= 1;
                pool[j] = pool[remaining];
            }
        }
        sync_random_seed(heap, interner, caller_env);
        return Ok(heap.alloc(RObject::Integer(
            chosen.into_iter().map(|v| v as i32).collect(),
        )));
    }

    // General vector population — preserve type and names exactly.
    let source = positional[0];
    let len = vector_length(heap, source).unwrap_or(0);
    let k = size.unwrap_or(len);
    let names: Vec<String> = match get_attrib(heap, interner, source, "names") {
        Some(names_id) => string_vec(heap, interner, names_id),
        None => Vec::new(),
    };
    if !replace && k > len {
        return Err(RSignal::Error(EvalError::Condition(
            "cannot take a sample larger than the population when 'replace = FALSE'".to_string(),
        )));
    }
    let mut chosen_idx: Vec<usize> = Vec::with_capacity(k);
    if !probs.is_empty() {
        if probs.len() != len {
            return Err(RSignal::Error(EvalError::Condition(
                "incorrect number of probabilities".to_string(),
            )));
        }
        chosen_idx = weighted_sample_indices_pure(heap, probs.as_slice(), k, replace)?;
    } else if replace || k < 2 {
        for _ in 0..k {
            let draw = r_core::rng::unif_index(heap, len as f64) as usize;
            chosen_idx.push(draw.min(len - 1));
        }
    } else {
        let mut pool: Vec<usize> = (0..len).collect();
        let mut remaining = len;
        for _ in 0..k {
            let j = r_core::rng::unif_index(heap, remaining as f64) as usize;
            let j = j.min(remaining - 1);
            chosen_idx.push(pool[j]);
            remaining -= 1;
            pool[j] = pool[remaining];
        }
    }
    let out_names: Vec<String> = if names.is_empty() {
        Vec::new()
    } else {
        chosen_idx
            .iter()
            .map(|i| names.get(*i).cloned().unwrap_or_default())
            .collect()
    };
    let result = match heap.object(source).cloned() {
        Some(RObject::Real(vals)) => heap.alloc(RObject::Real(
            chosen_idx
                .iter()
                .filter_map(|i| vals.get(*i).copied())
                .collect(),
        )),
        Some(RObject::Integer(vals)) => heap.alloc(RObject::Integer(
            chosen_idx
                .iter()
                .filter_map(|i| vals.get(*i).copied())
                .collect(),
        )),
        Some(RObject::Logical(vals)) => heap.alloc(RObject::Logical(
            chosen_idx
                .iter()
                .filter_map(|i| vals.get(*i).copied())
                .collect(),
        )),
        Some(RObject::String(vals)) => heap.alloc(RObject::String(
            chosen_idx
                .iter()
                .filter_map(|i| vals.get(*i).copied())
                .collect(),
        )),
        _ => heap.alloc(RObject::Integer(Vec::new())),
    };
    sync_random_seed(heap, interner, caller_env);
    if !out_names.is_empty() {
        let names_obj = heap.alloc(RObject::String(
            out_names
                .iter()
                .map(|n| interner.intern_string(n))
                .collect(),
        ));
        return copy_with_attrib(heap, interner, result, "names", names_obj).map_err(RSignal::from);
    }
    Ok(result)
}

/// GNU's PutRNGstate exactly — the shared r-core lattice owning the
/// true global frame; the caller environment rides the signature for
/// the legacy call sites only.
pub fn sync_random_seed(heap: &mut Heap, interner: &mut SymbolInterner, _caller_env: ValueId) {
    r_core::rng::sync_random_seed(heap, interner);
}

/// GNU's GetRNGstate exactly — the shared r-core import validating the
/// full kinds word before any state mutation.
pub fn import_random_seed(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    _caller_env: ValueId,
) -> Result<(), RSignal> {
    r_core::rng::import_random_seed(heap, interner)
}

/// runif(n, min, max) — n draws scaled onto [min, max] exactly as
/// GNU's stats layer composes over unif_rand.
pub fn runif_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    r_zoo(
        heap,
        interner,
        args,
        caller_env,
        &["min", "max"],
        &[0.0, 1.0],
        |rng, _, p| r_math::dist::uniform::runif(rng, p[0], p[1]),
    )
}

/// rnorm(n, mean, sd) — inversion normals scaled exactly as GNU.
pub fn rnorm_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(heap, interner, args, caller_env, &["n", "mean", "sd"])?;
    let n = slots[0]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|v| v.first().copied())
        .unwrap_or(1.0)
        .max(0.0) as usize;
    let mean = slots[1]
        .and_then(|v| reals_of_value(heap, v).ok())
        .unwrap_or_else(|| vec![0.0]);
    let sd = slots[2]
        .and_then(|v| reals_of_value(heap, v).ok())
        .unwrap_or_else(|| vec![1.0]);
    if n == 0 {
        return Ok(heap.alloc(RObject::Real(Vec::new())));
    }
    if mean.is_empty() || sd.is_empty() {
        r_math::error::warn_message_to("NAs produced", &mut heap.math.warnings);
        return Ok(heap.alloc(RObject::Real(vec![
            f64::from_bits(
                r_core::object::NA_REAL_BITS
            );
            n
        ])));
    }
    import_random_seed(heap, interner, caller_env)?;
    let mut out = Vec::with_capacity(n.min(10_000_000));
    for i in 0..n.min(10_000_000) {
        let mu = mean[i % mean.len()];
        let sigma = sd[i % sd.len()];
        let value = r_math::dist::normal::rnorm(&mut || heap.rng.unif(), mu, sigma);
        out.push(value);
    }
    if out.iter().any(|v| v.is_nan()) {
        r_math::error::warn_message_to("NAs produced", &mut heap.math.warnings);
    }
    sync_random_seed(heap, interner, caller_env);
    Ok(heap.alloc(RObject::Real(out)))
}

fn random_length(heap: &Heap, n: ValueId) -> Result<usize, EvalError> {
    let len = heap
        .object(n)
        .and_then(r_core::altrep::vector_len)
        .ok_or(EvalError::TypeError("invalid arguments"))?;
    if len != 1 {
        return Ok(len);
    }
    let value = reals_of_value(heap, n)?[0];
    if !value.is_finite() || value < 0.0 || value > usize::MAX as f64 {
        return Err(EvalError::TypeError("invalid arguments"));
    }
    Ok(value as usize)
}

/// Registered stats signed-rank and rank-sum draws use integer results
/// until a value overflows R's integer range.
pub fn rank_random(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    name: &str,
    values: &[ValueId],
) -> Result<(ValueId, bool), RSignal> {
    let (count, m, n) = match (name, values) {
        ("rsignrank", &[count, n]) => (count, None, n),
        ("rwilcox", &[count, m, n]) => (count, Some(reals_of_value(heap, m)?), n),
        _ => return Err(EvalError::TypeError("invalid arguments").into()),
    };
    let ns = reals_of_value(heap, n)?;
    let count = random_length(heap, count)?;
    heap.check_allocation(count, 4)?;
    if count == 0 || ns.is_empty() || m.as_ref().is_some_and(Vec::is_empty) {
        return Ok((
            heap.alloc(RObject::Integer(vec![r_core::object::NA_INTEGER; count])),
            count != 0,
        ));
    }
    let mut ints = Vec::new();
    ints.try_reserve_exact(count)
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    let mut reals: Option<Vec<f64>> = None;
    let mut warned = false;
    let mut ranks = Vec::new();
    r_core::rng::import_random_seed(heap, interner)?;
    for i in 0..count {
        let n = ns[i % ns.len()].round_ties_even();
        let x = if let Some(ms) = &m {
            let m = ms[i % ms.len()].round_ties_even();
            if m.is_nan() || n.is_nan() || m < 0.0 || n < 0.0 {
                f64::NAN
            } else if m == 0.0 || n == 0.0 {
                0.0
            } else {
                if m + n > i32::MAX as f64 {
                    return Err(
                        EvalError::TypeError("Wilcoxon population exceeds integer range").into(),
                    );
                }
                let k = (m + n) as usize;
                let output_bytes = count.saturating_mul(if reals.is_some() { 8 } else { 4 });
                heap.check_allocation(output_bytes.saturating_add(k.saturating_mul(4)), 1)?;
                ranks.clear();
                ranks
                    .try_reserve_exact(k)
                    .map_err(|_| EvalError::TypeError("Wilcoxon allocation error"))?;
                ranks.extend(0..k as i32);
                r_math::dist::wilcox::draw_rank_sum(&mut ranks, n as usize, |remaining| {
                    r_core::rng::unif_index(heap, remaining as f64) as usize
                })
            }
        } else {
            if n > i32::MAX as f64 {
                return Err(
                    EvalError::TypeError("signed-rank population exceeds integer range").into(),
                );
            }
            r_math::dist::signrank::rsignrank(&mut || heap.rng.unif(), n)
        };
        warned |= x.is_nan();
        if x > i32::MAX as f64 && reals.is_none() {
            heap.check_allocation(count, 12)?;
            let mut out = Vec::new();
            out.try_reserve_exact(count)
                .map_err(|_| EvalError::TypeError("allocation is too large"))?;
            out.extend(ints.drain(..).map(|v| {
                if v == r_core::object::NA_INTEGER {
                    f64::from_bits(r_core::object::NA_REAL_BITS)
                } else {
                    v as f64
                }
            }));
            ints = Vec::new();
            reals = Some(out);
        }
        if let Some(out) = &mut reals {
            out.push(x);
        } else {
            ints.push(if x.is_nan() {
                r_core::object::NA_INTEGER
            } else {
                x as i32
            });
        }
    }
    r_core::rng::sync_random_seed(heap, interner);
    Ok((
        heap.alloc(match reals {
            Some(out) => RObject::Real(out),
            None => RObject::Integer(ints),
        }),
        warned,
    ))
}

/// The shared vectorized random-generation skeleton: evaluate n plus the
/// distribution's parameter vectors, install the heap stream as nmath's
/// uniform source, then draw with GNU's parameter recycling exactly —
/// parameter i of draw k is element k % len exactly as R's vectorized
/// random functions recycle.
pub fn r_zoo(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    param_names: &[&str],
    defaults: &[f64],
    draw: impl Fn(&mut dyn FnMut() -> f64, &mut r_math::state::MathState, &[f64]) -> f64,
) -> EvalResult {
    let mut names: Vec<&str> = vec!["n"];
    names.extend_from_slice(param_names);
    let slots = eval_matched_args(heap, interner, args, caller_env, &names)?;
    let n = random_length(
        heap,
        slots[0].ok_or(EvalError::TypeError("invalid arguments"))?,
    )?;
    heap.check_allocation(n, 8)?;
    let mut params: Vec<Vec<f64>> = Vec::with_capacity(param_names.len());
    for (index, _name) in param_names.iter().enumerate() {
        let values = match slots[index + 1] {
            Some(value) => reals_of_value(heap, value)?,
            None => vec![defaults[index]],
        };
        params.push(values);
    }
    if n == 0 {
        return Ok(heap.alloc(RObject::Real(Vec::new())));
    }
    if params.iter().any(Vec::is_empty) {
        r_math::error::warn_message_to("NAs produced", &mut heap.math.warnings);
        return Ok(heap.alloc(RObject::Real(vec![
            f64::from_bits(
                r_core::object::NA_REAL_BITS
            );
            n
        ])));
    }
    let mut out = Vec::new();
    out.try_reserve_exact(n)
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    import_random_seed(heap, interner, caller_env)?;
    let mut draw_params = vec![0.0; params.len()];
    for i in 0..n {
        for (p, values) in draw_params.iter_mut().zip(&params) {
            *p = values[i % values.len()];
        }
        out.push(draw(&mut || heap.rng.unif(), &mut heap.math, &draw_params));
    }
    if out.iter().any(|v| v.is_nan()) {
        r_math::error::warn_message_to("NAs produced", &mut heap.math.warnings);
    }
    sync_random_seed(heap, interner, caller_env);
    Ok(heap.alloc(RObject::Real(out)))
}

/// GNU's integer-valued random draw allocation (stats/src/random.c):
/// return an integer vector (`NA_integer_` on NaN) whenever all finite
/// draws fit in 32-bit signed integers; promote to double if any draw
/// exceeds `INT_MAX`.
fn alloc_discrete_draws(heap: &mut Heap, draws: Vec<f64>) -> ValueId {
    let fits_i32 = draws
        .iter()
        .all(|&x| x.is_nan() || (x >= -(i32::MAX as f64) && x <= i32::MAX as f64));
    if fits_i32 {
        let ints: Vec<i32> = draws
            .into_iter()
            .map(|x| {
                if x.is_nan() {
                    r_core::object::NA_INTEGER
                } else {
                    x as i32
                }
            })
            .collect();
        heap.alloc(RObject::Integer(ints))
    } else {
        heap.alloc(RObject::Real(draws))
    }
}

/// Shared vectorized generator for integer-valued distributions (`rbinom`,
/// `rpois`, `rgeom`): same recycling and warning semantics as `r_zoo`,
/// returning `INTSXP` (with `NA_integer_` on NaN) unless a draw overflows
/// `INT_MAX`.
fn r_discrete_zoo(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    param_names: &[&str],
    defaults: &[f64],
    draw: impl Fn(&mut dyn FnMut() -> f64, &mut r_math::state::MathState, &[f64]) -> f64,
) -> EvalResult {
    let mut names: Vec<&str> = vec!["n"];
    names.extend_from_slice(param_names);
    let slots = eval_matched_args(heap, interner, args, caller_env, &names)?;
    let n = random_length(
        heap,
        slots[0].ok_or(EvalError::TypeError("invalid arguments"))?,
    )?;
    heap.check_allocation(n, 8)?;
    let mut params: Vec<Vec<f64>> = Vec::with_capacity(param_names.len());
    for (index, _name) in param_names.iter().enumerate() {
        let values = match slots[index + 1] {
            Some(value) => reals_of_value(heap, value)?,
            None => vec![defaults[index]],
        };
        params.push(values);
    }
    if n == 0 {
        return Ok(heap.alloc(RObject::Integer(Vec::new())));
    }
    if params.iter().any(Vec::is_empty) {
        r_math::error::warn_message_to("NAs produced", &mut heap.math.warnings);
        return Ok(heap.alloc(RObject::Integer(vec![r_core::object::NA_INTEGER; n])));
    }
    let mut out = Vec::new();
    out.try_reserve_exact(n)
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    import_random_seed(heap, interner, caller_env)?;
    let mut draw_params = vec![0.0; params.len()];
    for i in 0..n {
        for (p, values) in draw_params.iter_mut().zip(&params) {
            *p = values[i % values.len()];
        }
        out.push(draw(&mut || heap.rng.unif(), &mut heap.math, &draw_params));
    }
    if out.iter().any(|v| v.is_nan()) {
        r_math::error::warn_message_to("NAs produced", &mut heap.math.warnings);
    }
    sync_random_seed(heap, interner, caller_env);
    Ok(alloc_discrete_draws(heap, out))
}

macro_rules! discrete_zoo_primitive {
    ($name:ident, [$($param:literal),+], [$($default:expr),+], $draw:expr) => {
        pub fn $name(
            heap: &mut Heap,
            interner: &mut SymbolInterner,
            args: ValueId,
            caller_env: ValueId,
        ) -> EvalResult {
            r_discrete_zoo(heap, interner, args, caller_env, &[$($param),+], &[$($default),+], $draw)
        }
    };
}

macro_rules! zoo_primitive {
    ($name:ident, [$($param:literal),+], [$($default:expr),+], $draw:expr) => {
        pub fn $name(
            heap: &mut Heap,
            interner: &mut SymbolInterner,
            args: ValueId,
            caller_env: ValueId,
        ) -> EvalResult {
            r_zoo(heap, interner, args, caller_env, &[$($param),+], &[$($default),+], $draw)
        }
    };
}

discrete_zoo_primitive!(
    rbinom_primitive,
    ["size", "prob"],
    [1.0, 0.5],
    |rng: &mut dyn FnMut() -> f64, ms: &mut r_math::state::MathState, ps: &[f64]| {
        r_math::dist::binomial::rbinom(rng, ms, ps[0], ps[1])
    }
);
discrete_zoo_primitive!(
    rpois_primitive,
    ["lambda"],
    [1.0],
    |rng: &mut dyn FnMut() -> f64, ms: &mut r_math::state::MathState, ps: &[f64]| {
        r_math::dist::poisson::rpois(rng, ms, ps[0])
    }
);
/// rbeta(n, shape1, shape2, ncp = 0) — GNU's distn.R arrangement:
/// central `rbeta` when `ncp` is omitted; otherwise
/// `X <- rchisq(n, 2*shape1, ncp = ncp); X / (X + rchisq(n, 2*shape2))`.
pub fn rbeta_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(
        heap,
        interner,
        args,
        caller_env,
        &["n", "shape1", "shape2", "ncp"],
    )?;
    let n = random_length(
        heap,
        slots[0].ok_or(EvalError::TypeError("invalid arguments"))?,
    )?;
    heap.check_allocation(n, 8)?;
    let shape1s = match slots[1] {
        Some(v) => reals_of_value(heap, v)?,
        None => vec![1.0],
    };
    let shape2s = match slots[2] {
        Some(v) => reals_of_value(heap, v)?,
        None => vec![1.0],
    };
    let ncps = match slots[3] {
        Some(v) => Some(reals_of_value(heap, v)?),
        None => None,
    };
    if n == 0 {
        return Ok(heap.alloc(RObject::Real(Vec::new())));
    }
    let empty_param =
        shape1s.is_empty() || shape2s.is_empty() || ncps.as_ref().is_some_and(Vec::is_empty);
    if empty_param {
        r_math::error::warn_message_to("NAs produced", &mut heap.math.warnings);
        return Ok(heap.alloc(RObject::Real(vec![
            f64::from_bits(
                r_core::object::NA_REAL_BITS
            );
            n
        ])));
    }
    let mut out = Vec::new();
    out.try_reserve_exact(n)
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    import_random_seed(heap, interner, caller_env)?;
    let mut warned = false;
    match &ncps {
        None => {
            for i in 0..n {
                let s1 = shape1s[i % shape1s.len()];
                let s2 = shape2s[i % shape2s.len()];
                let val =
                    r_math::dist::beta::rbeta(&mut || heap.rng.unif(), &mut heap.math, s1, s2);
                if val.is_nan() {
                    warned = true;
                }
                out.push(val);
            }
        }
        Some(nv) => {
            let mut xs = Vec::with_capacity(n);
            for i in 0..n {
                let s1 = shape1s[i % shape1s.len()];
                let ncp = nv[i % nv.len()];
                let x = r_math::dist::nchisq::rnchisq(
                    &mut || heap.rng.unif(),
                    &mut heap.math,
                    2.0 * s1,
                    ncp,
                );
                if x.is_nan() {
                    warned = true;
                }
                xs.push(x);
            }
            for (i, x) in xs.into_iter().enumerate() {
                let s2 = shape2s[i % shape2s.len()];
                let y =
                    r_math::dist::chisq::rchisq(&mut || heap.rng.unif(), &mut heap.math, 2.0 * s2);
                if y.is_nan() {
                    warned = true;
                }
                let val = x / (x + y);
                if val.is_nan() {
                    warned = true;
                }
                out.push(val);
            }
        }
    }
    if warned {
        r_math::error::warn_message_to("NAs produced", &mut heap.math.warnings);
    }
    sync_random_seed(heap, interner, caller_env);
    Ok(heap.alloc(RObject::Real(out)))
}

/// rchisq(n, df, ncp = 0) — GNU's distn.R arrangement: central `rchisq`
/// when `ncp` is omitted; `rnchisq(n, df, ncp)` when `ncp` is supplied.
pub fn rchisq_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(heap, interner, args, caller_env, &["n", "df", "ncp"])?;
    let n = random_length(
        heap,
        slots[0].ok_or(EvalError::TypeError("invalid arguments"))?,
    )?;
    heap.check_allocation(n, 8)?;
    let dfs = match slots[1] {
        Some(v) => reals_of_value(heap, v)?,
        None => vec![1.0],
    };
    let ncps = match slots[2] {
        Some(v) => Some(reals_of_value(heap, v)?),
        None => None,
    };
    if n == 0 {
        return Ok(heap.alloc(RObject::Real(Vec::new())));
    }
    if dfs.is_empty() || ncps.as_ref().is_some_and(Vec::is_empty) {
        r_math::error::warn_message_to("NAs produced", &mut heap.math.warnings);
        return Ok(heap.alloc(RObject::Real(vec![
            f64::from_bits(
                r_core::object::NA_REAL_BITS
            );
            n
        ])));
    }
    let mut out = Vec::new();
    out.try_reserve_exact(n)
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    import_random_seed(heap, interner, caller_env)?;
    for i in 0..n {
        let df = dfs[i % dfs.len()];
        let draw = match &ncps {
            Some(nv) => r_math::dist::nchisq::rnchisq(
                &mut || heap.rng.unif(),
                &mut heap.math,
                df,
                nv[i % nv.len()],
            ),
            None => r_math::dist::chisq::rchisq(&mut || heap.rng.unif(), &mut heap.math, df),
        };
        out.push(draw);
    }
    if out.iter().any(|v| v.is_nan()) {
        r_math::error::warn_message_to("NAs produced", &mut heap.math.warnings);
    }
    sync_random_seed(heap, interner, caller_env);
    Ok(heap.alloc(RObject::Real(out)))
}

/// rt(n, df, ncp) — GNU's distn.R arrangement: central `rt` when `ncp`
/// is omitted; otherwise `rnorm(n, ncp) / sqrt(rchisq(n, df) / df)`.
pub fn rt_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(heap, interner, args, caller_env, &["n", "df", "ncp"])?;
    let n = random_length(
        heap,
        slots[0].ok_or(EvalError::TypeError("invalid arguments"))?,
    )?;
    heap.check_allocation(n, 8)?;
    let dfs = match slots[1] {
        Some(v) => reals_of_value(heap, v)?,
        None => vec![1.0],
    };
    let ncps = match slots[2] {
        Some(v) => Some(reals_of_value(heap, v)?),
        None => None,
    };
    if n == 0 {
        return Ok(heap.alloc(RObject::Real(Vec::new())));
    }
    if dfs.is_empty() || ncps.as_ref().is_some_and(Vec::is_empty) {
        r_math::error::warn_message_to("NAs produced", &mut heap.math.warnings);
        return Ok(heap.alloc(RObject::Real(vec![
            f64::from_bits(
                r_core::object::NA_REAL_BITS
            );
            n
        ])));
    }
    let mut out = Vec::new();
    out.try_reserve_exact(n)
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    import_random_seed(heap, interner, caller_env)?;
    let mut warned = false;
    match &ncps {
        None => {
            for i in 0..n {
                let df = dfs[i % dfs.len()];
                let draw = r_math::dist::t_dist::rt(&mut || heap.rng.unif(), &mut heap.math, df);
                if draw.is_nan() {
                    warned = true;
                }
                out.push(draw);
            }
        }
        Some(nv) => {
            let mut nums = Vec::with_capacity(n);
            for i in 0..n {
                let ncp = nv[i % nv.len()];
                let num = r_math::dist::normal::rnorm(&mut || heap.rng.unif(), ncp, 1.0);
                if num.is_nan() {
                    warned = true;
                }
                nums.push(num);
            }
            for (i, num) in nums.into_iter().enumerate() {
                let df = dfs[i % dfs.len()];
                let chi = r_math::dist::chisq::rchisq(&mut || heap.rng.unif(), &mut heap.math, df);
                if chi.is_nan() {
                    warned = true;
                }
                let draw = num / (chi / df).sqrt();
                if draw.is_nan() {
                    warned = true;
                }
                out.push(draw);
            }
        }
    }
    if warned {
        r_math::error::warn_message_to("NAs produced", &mut heap.math.warnings);
    }
    sync_random_seed(heap, interner, caller_env);
    Ok(heap.alloc(RObject::Real(out)))
}

/// rf(n, df1, df2, ncp) — GNU's distn.R arrangement: central `rf` when
/// `ncp` is omitted; otherwise
/// `(rchisq(n, df1, ncp = ncp) / df1) / (rchisq(n, df2) / df2)`.
pub fn rf_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(
        heap,
        interner,
        args,
        caller_env,
        &["n", "df1", "df2", "ncp"],
    )?;
    let n = random_length(
        heap,
        slots[0].ok_or(EvalError::TypeError("invalid arguments"))?,
    )?;
    heap.check_allocation(n, 8)?;
    let df1s = match slots[1] {
        Some(v) => reals_of_value(heap, v)?,
        None => vec![1.0],
    };
    let df2s = match slots[2] {
        Some(v) => reals_of_value(heap, v)?,
        None => vec![1.0],
    };
    let ncps = match slots[3] {
        Some(v) => Some(reals_of_value(heap, v)?),
        None => None,
    };
    if n == 0 {
        return Ok(heap.alloc(RObject::Real(Vec::new())));
    }
    if df1s.is_empty() || df2s.is_empty() || ncps.as_ref().is_some_and(Vec::is_empty) {
        r_math::error::warn_message_to("NAs produced", &mut heap.math.warnings);
        return Ok(heap.alloc(RObject::Real(vec![
            f64::from_bits(
                r_core::object::NA_REAL_BITS
            );
            n
        ])));
    }
    let mut out = Vec::new();
    out.try_reserve_exact(n)
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    import_random_seed(heap, interner, caller_env)?;
    let mut warned = false;
    match &ncps {
        None => {
            for i in 0..n {
                let df1 = df1s[i % df1s.len()];
                let df2 = df2s[i % df2s.len()];
                let draw =
                    r_math::dist::f_dist::rf(&mut || heap.rng.unif(), &mut heap.math, df1, df2);
                if draw.is_nan() {
                    warned = true;
                }
                out.push(draw);
            }
        }
        Some(nv) => {
            let mut nums = Vec::with_capacity(n);
            for i in 0..n {
                let df1 = df1s[i % df1s.len()];
                let ncp = nv[i % nv.len()];
                let chi1 = r_math::dist::nchisq::rnchisq(
                    &mut || heap.rng.unif(),
                    &mut heap.math,
                    df1,
                    ncp,
                );
                if chi1.is_nan() {
                    warned = true;
                }
                nums.push(chi1 / df1);
            }
            for (i, num) in nums.into_iter().enumerate() {
                let df2 = df2s[i % df2s.len()];
                let chi2 =
                    r_math::dist::chisq::rchisq(&mut || heap.rng.unif(), &mut heap.math, df2);
                if chi2.is_nan() {
                    warned = true;
                }
                let draw = num / (chi2 / df2);
                if draw.is_nan() {
                    warned = true;
                }
                out.push(draw);
            }
        }
    }
    if warned {
        r_math::error::warn_message_to("NAs produced", &mut heap.math.warnings);
    }
    sync_random_seed(heap, interner, caller_env);
    Ok(heap.alloc(RObject::Real(out)))
}
zoo_primitive!(
    rlnorm_primitive,
    ["meanlog", "sdlog"],
    [0.0, 1.0],
    |rng: &mut dyn FnMut() -> f64, _ms: &mut r_math::state::MathState, ps: &[f64]| {
        r_math::dist::lnorm::rlnorm(rng, ps[0], ps[1])
    }
);
zoo_primitive!(
    rlogis_primitive,
    ["location", "scale"],
    [0.0, 1.0],
    |rng: &mut dyn FnMut() -> f64, _ms: &mut r_math::state::MathState, ps: &[f64]| {
        r_math::dist::logistic::rlogis(rng, ps[0], ps[1])
    }
);
zoo_primitive!(
    rcauchy_primitive,
    ["location", "scale"],
    [0.0, 1.0],
    |rng: &mut dyn FnMut() -> f64, _ms: &mut r_math::state::MathState, ps: &[f64]| {
        r_math::dist::cauchy::rcauchy(rng, ps[0], ps[1])
    }
);
discrete_zoo_primitive!(
    rgeom_primitive,
    ["prob"],
    [0.5],
    |rng: &mut dyn FnMut() -> f64, ms: &mut r_math::state::MathState, ps: &[f64]| {
        r_math::dist::geometric::rgeom(rng, ms, ps[0])
    }
);
zoo_primitive!(
    rweibull_primitive,
    ["shape", "scale"],
    [1.0, 1.0],
    |rng: &mut dyn FnMut() -> f64, _ms: &mut r_math::state::MathState, ps: &[f64]| {
        r_math::dist::weibull::rweibull(rng, ps[0], ps[1])
    }
);
/// rnbinom(n, size, prob, mu) — GNU's distn.R arrangement: when `mu` is
/// supplied, route directly to `rnbinom_mu` (preserving `size = Inf` and
/// large-`size` Poisson limits); reject specifying both `prob` and `mu`.
pub fn rnbinom_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(
        heap,
        interner,
        args,
        caller_env,
        &["n", "size", "prob", "mu"],
    )?;
    if slots[2].is_some() && slots[3].is_some() {
        return Err(EvalError::TypeError("'prob' and 'mu' both specified").into());
    }
    let n = random_length(
        heap,
        slots[0].ok_or(EvalError::TypeError("invalid arguments"))?,
    )?;
    heap.check_allocation(n, 8)?;
    let sizes = match slots[1] {
        Some(v) => reals_of_value(heap, v)?,
        None => vec![1.0],
    };
    let probs = match slots[2] {
        Some(v) => Some(reals_of_value(heap, v)?),
        None => None,
    };
    let mus = match slots[3] {
        Some(v) => Some(reals_of_value(heap, v)?),
        None => None,
    };
    if n == 0 {
        return Ok(heap.alloc(RObject::Integer(Vec::new())));
    }
    let empty_param = sizes.is_empty()
        || probs.as_ref().is_some_and(Vec::is_empty)
        || mus.as_ref().is_some_and(Vec::is_empty);
    if empty_param {
        r_math::error::warn_message_to("NAs produced", &mut heap.math.warnings);
        return Ok(heap.alloc(RObject::Integer(vec![r_core::object::NA_INTEGER; n])));
    }
    let mut out = Vec::new();
    out.try_reserve_exact(n)
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    import_random_seed(heap, interner, caller_env)?;
    {
        let rng = &mut heap.rng;
        let mut unif = move || rng.unif();
        for i in 0..n {
            let size = sizes[i % sizes.len()];
            let draw = match (&probs, &mus) {
                (Some(pv), None) => {
                    r_math::dist::nbinom::rnbinom(&mut unif, &mut heap.math, size, pv[i % pv.len()])
                }
                (None, Some(mv)) => r_math::dist::nbinom::rnbinom_mu(
                    &mut unif,
                    &mut heap.math,
                    size,
                    mv[i % mv.len()],
                ),
                _ => f64::NAN,
            };
            out.push(draw);
        }
    }
    if out.iter().any(|v| v.is_nan()) {
        r_math::error::warn_message_to("NAs produced", &mut heap.math.warnings);
    }
    sync_random_seed(heap, interner, caller_env);
    Ok(alloc_discrete_draws(heap, out))
}

/// rgamma(n, shape, rate, scale) — GNU's parameterization exactly: scale
/// defaults to 1/rate and an explicit scale overrides rate.
pub fn rgamma_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(
        heap,
        interner,
        args,
        caller_env,
        &["n", "shape", "rate", "scale"],
    )?;
    let n = random_length(
        heap,
        slots[0].ok_or(EvalError::TypeError("invalid arguments"))?,
    )?;
    heap.check_allocation(n, 8)?;
    let shapes = match slots[1] {
        Some(v) => reals_of_value(heap, v)?,
        None => vec![1.0],
    };
    let rates = match slots[2] {
        Some(v) => reals_of_value(heap, v)?,
        None => vec![1.0],
    };
    let scales = match slots[3] {
        Some(v) => Some(reals_of_value(heap, v)?),
        None => None,
    };
    if n == 0 {
        return Ok(heap.alloc(RObject::Real(Vec::new())));
    }
    let empty_param =
        shapes.is_empty() || rates.is_empty() || scales.as_ref().is_some_and(Vec::is_empty);
    if empty_param {
        r_math::error::warn_message_to("NAs produced", &mut heap.math.warnings);
        return Ok(heap.alloc(RObject::Real(vec![
            f64::from_bits(
                r_core::object::NA_REAL_BITS
            );
            n
        ])));
    }
    let mut out = Vec::new();
    out.try_reserve_exact(n)
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    import_random_seed(heap, interner, caller_env)?;
    {
        let rng = &mut heap.rng;
        let mut unif = move || rng.unif();
        for i in 0..n {
            let shape = shapes[i % shapes.len()];
            let scale = match &scales {
                Some(values) => values[i % values.len()],
                None => 1.0 / rates[i % rates.len()],
            };
            out.push(r_math::dist::gamma::rgamma(
                &mut unif,
                &mut heap.math,
                shape,
                scale,
            ));
        }
    }
    if out.iter().any(|v| v.is_nan()) {
        r_math::error::warn_message_to("NAs produced", &mut heap.math.warnings);
    }
    sync_random_seed(heap, interner, caller_env);
    Ok(heap.alloc(RObject::Real(out)))
}

/// rexp(n, rate) — GNU's rate parameterization exactly: the kernel takes
/// the scale, which is the rate's reciprocal.
pub fn rexp_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    r_zoo(
        heap,
        interner,
        args,
        caller_env,
        &["rate"],
        &[1.0],
        |rng: &mut dyn FnMut() -> f64, _ms: &mut r_math::state::MathState, ps: &[f64]| {
            r_math::dist::exponential::rexp(rng, 1.0 / ps[0])
        },
    )
}

/// rhyper(nn, m, n, k) — GNU's urn parameterization exactly: m white
/// balls, n black, k drawn.
pub fn rhyper_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(heap, interner, args, caller_env, &["nn", "m", "n", "k"])?;
    let nn = random_length(
        heap,
        slots[0].ok_or(EvalError::TypeError("invalid arguments"))?,
    )?;
    heap.check_allocation(nn, 8)?;
    let ms = match slots[1] {
        Some(v) => reals_of_value(heap, v)?,
        None => vec![1.0],
    };
    let ns = match slots[2] {
        Some(v) => reals_of_value(heap, v)?,
        None => vec![1.0],
    };
    let ks = match slots[3] {
        Some(v) => reals_of_value(heap, v)?,
        None => vec![1.0],
    };
    if nn == 0 {
        return Ok(heap.alloc(RObject::Integer(Vec::new())));
    }
    if ms.is_empty() || ns.is_empty() || ks.is_empty() {
        r_math::error::warn_message_to("NAs produced", &mut heap.math.warnings);
        return Ok(heap.alloc(RObject::Integer(vec![r_core::object::NA_INTEGER; nn])));
    }
    let mut out = Vec::new();
    out.try_reserve_exact(nn)
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    import_random_seed(heap, interner, caller_env)?;
    {
        let rng = &mut heap.rng;
        let mut unif = move || rng.unif();
        for i in 0..nn {
            out.push(r_math::dist::hypergeometric::rhyper(
                &mut unif,
                &mut heap.math,
                ms[i % ms.len()],
                ns[i % ns.len()],
                ks[i % ks.len()],
            ));
        }
    }
    if out.iter().any(|v| v.is_nan()) {
        r_math::error::warn_message_to("NAs produced", &mut heap.math.warnings);
    }
    sync_random_seed(heap, interner, caller_env);
    Ok(alloc_discrete_draws(heap, out))
}
