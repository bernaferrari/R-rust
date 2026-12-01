//! Contingency-table and two-sample randomization algorithms — AS 159,
//! Smirnov simulation, and the `.r2dtable` primitive surface.

use crate::random::{import_random_seed, sync_random_seed};
use r_core::eval::{EvalError, EvalResult};
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;
use r_core::prim::{eval_args, eval_matched_args, reals_of_value};

/// Algorithm AS 159 exactly — the random two-way contingency table with
/// fixed margins, consuming exactly one uniform per cell plus the
/// rejection-resampling uniforms exactly as GNU's rcont2 arrangement.
/// The matrix fills column-major as matrix[l + m * nrow].
#[allow(clippy::too_many_arguments)]
pub fn rcont2(
    rng: &mut dyn FnMut() -> f64,
    nrow: usize,
    ncol: usize,
    nrowt: &[i32],
    ncolt: &[i32],
    ntotal: i32,
    fact: &[f64],
    jwork: &mut [i32],
    matrix: &mut [i32],
) {
    let nr_1 = nrow - 1;
    let nc_1 = ncol - 1;
    let mut ib = 0i32;
    jwork[..nc_1].copy_from_slice(&ncolt[..nc_1]);
    let mut jc = ntotal;
    for l in 0..nr_1 {
        let mut ia = nrowt[l];
        let mut ic = jc;
        jc -= ia;
        for m in 0..nc_1 {
            let id = jwork[m];
            let ie = ic;
            ib = ie - ia;
            let ii = ib - id;
            ic -= id;
            if ie == 0 {
                for j in m..nc_1 {
                    matrix[l + j * nrow] = 0;
                }
                ia = 0;
                break;
            }
            let mut u = rng();
            let nlm_done = 'outer: loop {
                // The conditional expected value of the cell exactly as
                // AS 159's arrangement.
                let mut nlm = (ia as f64 * (id as f64 / ie as f64) + 0.5) as i32;
                let x0 =
                    (fact[ia as usize] + fact[ib as usize] + fact[ic as usize] + fact[id as usize]
                        - fact[ie as usize]
                        - fact[nlm as usize]
                        - fact[(id - nlm) as usize]
                        - fact[(ia - nlm) as usize]
                        - fact[(ii + nlm) as usize])
                        .exp();
                if x0 >= u {
                    break 'outer nlm;
                }
                let mut x = x0;
                let mut sumprb = x0;
                let mut y = x0;
                let mut nll = nlm;
                // The zigzag exactly — increment and decrement loops
                // interleaving as the do-while lattice arranges.
                let zigzag: Option<i32> = 'zig: {
                    loop {
                        let jj = ((id - nlm) as f64) * ((ia - nlm) as f64);
                        let lsp = nlm == ia || nlm == id;
                        if !lsp {
                            nlm += 1;
                            x *= jj / ((nlm as f64) * ((ii + nlm) as f64));
                            sumprb += x;
                            if sumprb >= u {
                                break 'zig Some(nlm);
                            }
                        }
                        loop {
                            let j2 = (nll as f64) * ((ii + nll) as f64);
                            let lsm = nll == 0;
                            if lsm {
                                break;
                            }
                            nll -= 1;
                            y *= j2 / (((id - nll) as f64) * ((ia - nll) as f64));
                            sumprb += y;
                            if sumprb >= u {
                                break 'zig Some(nll);
                            }
                            if !lsp {
                                break;
                            }
                        }
                        if lsp {
                            break 'zig None;
                        }
                    }
                };
                if let Some(final_nlm) = zigzag {
                    break 'outer final_nlm;
                }
                u = sumprb * rng();
            };
            matrix[l + m * nrow] = nlm_done;
            ia -= nlm_done;
            jwork[m] -= nlm_done;
        }
        matrix[l + nc_1 * nrow] = ia;
    }
    for m in 0..nc_1 {
        matrix[nr_1 + m * nrow] = jwork[m];
    }
    matrix[nr_1 + nc_1 * nrow] = ib - matrix[nr_1 + (nc_1 - 1) * nrow];
}

/// rsmirnov(n, sizes, alternative) — GNU's Smirnov_sim arrangement
/// exactly: per draw a randomization table over the pooled sample, the
/// statistic the maximal cumulative ecdf difference exactly as the
/// two-sample lattice arranges.
pub fn rsmirnov_primitive(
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
        &["n", "sizes", "z", "alternative"],
    )?;
    let n = slots[0]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|v| v.first().copied())
        .unwrap_or(0.0)
        .max(0.0)
        .floor() as usize;
    let sizes: Vec<f64> = slots[1]
        .and_then(|v| reals_of_value(heap, v).ok())
        .unwrap_or_default();
    if sizes.len() != 2 {
        return Err(EvalError::TypeError("argument 'sizes' must be a vector of length 2").into());
    }
    let alternative = slots[3]
        .and_then(|v| match heap.object(v) {
            Some(RObject::String(vals)) if !vals.is_empty() => {
                Some(interner.string_text(vals[0]).to_string())
            }
            _ => None,
        })
        .unwrap_or_else(|| "two.sided".to_string());
    let two_sided = alternative != "less" && alternative != "greater";
    let nx = sizes[0].floor() as i32;
    let ny = sizes[1].floor() as i32;
    // GNU's less arrangement exactly — the sample sizes swap.
    let (c0, c1) = if alternative == "less" {
        (ny, nx)
    } else {
        (nx, ny)
    };
    let total = (nx + ny) as usize;
    let nrowt: Vec<i32> = vec![1; total];
    let ncolt: Vec<i32> = vec![c0, c1];
    import_random_seed(heap, interner, caller_env)?;
    let mut out = Vec::with_capacity(n.min(10_000_000));
    {
        let rng = &mut heap.rng;
        let mut unif = move || rng.unif();
        // fact[i] = lgamma(i+1) exactly as the log-factorial lattice.
        let mut fact = vec![0.0f64; total + 1];
        for i in 2..=total {
            fact[i] = fact[i - 1] + (i as f64).ln();
        }
        let mut jwork = vec![0i32; 2];
        let mut observed = vec![0i32; total * 2];
        for draw in 0..n.min(10_000_000) {
            let _ = draw;
            rcont2(
                &mut unif,
                total,
                2,
                &nrowt,
                &ncolt,
                total as i32,
                &fact,
                &mut jwork,
                &mut observed,
            );
            let mut stat = 0.0f64;
            let mut cs0 = 0i64;
            let mut cs1 = 0i64;
            for j in 0..total {
                cs0 += observed[j] as i64;
                cs1 += observed[total + j] as i64;
                let mut diff = (cs0 as f64) / (c0 as f64) - (cs1 as f64) / (c1 as f64);
                if two_sided {
                    diff = diff.abs();
                }
                if diff > stat {
                    stat = diff;
                }
            }
            out.push(stat);
        }
    }
    sync_random_seed(heap, interner, caller_env);
    Ok(heap.alloc(RObject::Real(out)))
}

/// .r2dtable(n, r, c) — GNU's r2dtable arrangement exactly: Patefield's
/// AS 159 conditional cell lattice through rcont2, every draw consuming
/// the shared session RNG exactly as the C arrangement streams.
pub fn r2dtable_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let v = eval_args(heap, interner, args, caller_env, 3)?;
    let integer_vec = |heap: &Heap, val: ValueId| -> Option<Vec<i32>> {
        match heap.object(val) {
            Some(RObject::Integer(vals)) => Some(vals.clone()),
            _ => None,
        }
    };
    let n_vals = integer_vec(heap, v[0]).ok_or(EvalError::TypeError("invalid argument 'n'"))?;
    if n_vals.len() != 1 || n_vals[0] < 0 {
        return Err(EvalError::TypeError("invalid argument 'n'").into());
    }
    let n = n_vals[0] as usize;
    let r = integer_vec(heap, v[1]).ok_or(EvalError::TypeError("invalid argument 'r'"))?;
    let c = integer_vec(heap, v[2]).ok_or(EvalError::TypeError("invalid argument 'c'"))?;
    if r.len() < 2 || r.iter().any(|&x| x < 0) {
        return Err(EvalError::TypeError("invalid argument 'r'").into());
    }
    if c.len() < 2 || c.iter().any(|&x| x < 0) {
        return Err(EvalError::TypeError("invalid argument 'c'").into());
    }
    let r_total = r.iter().map(|&x| x as i64).sum::<i64>();
    let c_total = c.iter().map(|&x| x as i64).sum::<i64>();
    if r_total != c_total {
        return Err(EvalError::TypeError("arguments 'r' and 'c' must have the same sums").into());
    }
    if r_total > i32::MAX as i64 {
        return Err(EvalError::Condition("allocation is too large".to_string()).into());
    }
    let total = r_total as i32;
    if n == 0 {
        return Ok(heap.alloc(RObject::List(vec![])));
    }
    import_random_seed(heap, interner, caller_env)?;
    let nrow_i32 = i32::try_from(r.len())
        .map_err(|_| EvalError::Condition("allocation is too large".to_string()))?;
    let ncol_i32 = i32::try_from(c.len())
        .map_err(|_| EvalError::Condition("allocation is too large".to_string()))?;
    let cells = r
        .len()
        .checked_mul(c.len())
        .ok_or(EvalError::Condition("allocation is too large".to_string()))?;
    // Pre-allocation admission exactly as the vector lattice arranges —
    // factorials, the per-draw matrices, the handles and the dim lattice
    // projected against the host's memory cap before committing.
    let bytes = (total as usize)
        .checked_add(1)
        .and_then(|b| b.checked_mul(8))
        .and_then(|b| {
            n.checked_mul(cells)
                .and_then(|m| m.checked_mul(4))
                .and_then(|m| b.checked_add(m))
        })
        .and_then(|b| {
            n.checked_mul(std::mem::size_of::<ValueId>())
                .and_then(|m| b.checked_add(m))
        })
        .and_then(|b| c.len().checked_mul(4).and_then(|m| b.checked_add(m)))
        .and_then(|b| b.checked_add(8))
        .ok_or(EvalError::Condition("allocation is too large".to_string()))?;
    if let Some(cap) = heap.limits.memory_cap_bytes {
        let projected = heap.payload_bytes().saturating_add(bytes);
        if projected > cap {
            return Err(EvalError::Condition("memory limit exceeded".to_string()).into());
        }
    }
    let mut fact: Vec<f64> = Vec::new();
    fact.try_reserve_exact(total as usize + 1)
        .map_err(|_| EvalError::Condition("allocation is too large".to_string()))?;
    fact.extend((0..=total).map(|i| {
        r_math::special::gamma::lgammafn_with_warnings(i as f64 + 1.0, &mut heap.math.warnings)
    }));
    let dims = heap.alloc(RObject::Integer(vec![nrow_i32, ncol_i32]));
    let tag = heap.alloc(RObject::Symbol {
        name: interner.intern_symbol("dim"),
        value: ValueId::UNBOUND,
        internal: ValueId::NIL,
    });
    let attr = heap.alloc(RObject::Pairlist {
        car: dims,
        cdr: ValueId::NIL,
        tag,
    });
    let mut jwork: Vec<i32> = Vec::new();
    jwork
        .try_reserve_exact(c.len())
        .map_err(|_| EvalError::Condition("allocation is too large".to_string()))?;
    jwork.resize(c.len(), 0);
    let mut out: Vec<ValueId> = Vec::new();
    out.try_reserve_exact(n)
        .map_err(|_| EvalError::Condition("allocation is too large".to_string()))?;
    for _ in 0..n {
        let mut matrix: Vec<i32> = Vec::new();
        matrix
            .try_reserve_exact(cells)
            .map_err(|_| EvalError::Condition("allocation is too large".to_string()))?;
        matrix.resize(cells, 0);
        rcont2(
            &mut || heap.rng.unif(),
            r.len(),
            c.len(),
            &r,
            &c,
            total,
            &fact,
            &mut jwork,
            &mut matrix,
        );
        let id = heap.alloc(RObject::Integer(matrix));
        heap.get_mut(id).expect("fresh matrix").attrib = attr;
        out.push(id);
    }
    sync_random_seed(heap, interner, caller_env);
    Ok(heap.alloc(RObject::List(out)))
}
