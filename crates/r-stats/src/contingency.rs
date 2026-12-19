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
#[allow(clippy::too_many_arguments)] // parameter list mirrors GNU's Algorithm AS 159 rcont2 signature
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
                // interleaving in the do-while loop.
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
/// two-sample test defines.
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
        // fact[i] = lgamma(i+1) log-factorial table.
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

/// Compatibility entry for the historical .r2dtable primitive.
pub fn r2dtable_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let values = eval_args(heap, interner, args, caller_env, 3)?;
    let Some(RObject::Integer(n)) = heap.object(values[0]) else {
        return Err(EvalError::TypeError("invalid argument 'n'").into());
    };
    let &[count] = n.as_slice() else {
        return Err(EvalError::TypeError("invalid argument 'n'").into());
    };
    r2dtable_native(heap, interner, caller_env, count, values[1], values[2])
}

fn too_large() -> EvalError {
    EvalError::TypeError("allocation is too large")
}

fn buffer<T>(n: usize) -> Result<Vec<T>, EvalError> {
    let mut data = Vec::new();
    data.try_reserve_exact(n).map_err(|_| too_large())?;
    Ok(data)
}

fn margin<'a>(
    heap: &'a Heap,
    id: ValueId,
    error: &'static str,
) -> Result<(&'a [i32], i32), EvalError> {
    let Some(RObject::Integer(v)) = heap.object(id) else {
        return Err(EvalError::TypeError(error));
    };
    if v.len() < 2 || v.len() > i32::MAX as usize || v.iter().any(|&x| x < 0) {
        return Err(EvalError::TypeError(error));
    }
    let total = v
        .iter()
        .try_fold(0i32, |sum, &v| sum.checked_add(v))
        .ok_or_else(too_large)?;
    Ok((v, total))
}

/// stats/src/random.c::r2dtable. The public wrapper validates margins, but
/// the registered provider must also be safe when called directly.
pub fn r2dtable_native(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    caller_env: ValueId,
    count: i32,
    rows: ValueId,
    columns: ValueId,
) -> EvalResult {
    let n = usize::try_from(count).map_err(|_| EvalError::TypeError("invalid argument 'n'"))?;
    let roots = heap.eval.eval_roots.frame();
    let rows = roots.protect(r_core::prim::materialize_operand(heap, rows)?);
    let columns = roots.protect(r_core::prim::materialize_operand(heap, columns)?);
    let (r, total) = margin(heap, rows, "invalid argument 'r'")?;
    let (c, other) = margin(heap, columns, "invalid argument 'c'")?;
    if total != other {
        return Err(EvalError::TypeError("arguments 'r' and 'c' must have the same sums").into());
    }
    if n == 0 {
        // GetRNGstate/PutRNGstate also run for a zero-length request.
        import_random_seed(heap, interner, caller_env)?;
        sync_random_seed(heap, interner, caller_env);
        return Ok(heap.alloc(RObject::List(Vec::new())));
    }

    let nr = r.len();
    let nc = c.len();
    let nf = total as usize + 1;
    let cells = nr.checked_mul(nc).ok_or_else(too_large)?;
    // Account for every simultaneously live output, the result list,
    // rooted handles, the two margin copies, jwork, and log factorials.
    let scratch = nf
        .checked_mul(size_of::<f64>())
        .and_then(|bytes| {
            bytes.checked_add(
                nr.checked_add(nc.checked_mul(2)?)?
                    .checked_mul(size_of::<i32>())?,
            )
        })
        .and_then(|bytes| bytes.checked_add(n.checked_mul(size_of::<ValueId>())?))
        .ok_or_else(too_large)?;
    let bytes = cells
        .checked_mul(size_of::<i32>())
        .and_then(|x| x.checked_add(size_of::<ValueId>()))
        .and_then(|x| x.checked_mul(n))
        .and_then(|x| x.checked_add(scratch))
        .and_then(|x| x.checked_add(2 * size_of::<i32>()))
        .ok_or_else(too_large)?;
    heap.check_allocation(bytes, 1)?;
    if bytes > heap.limits.memory_cap_bytes.unwrap_or(1 << 30) {
        return Err(too_large().into());
    }
    let _scratch = heap.reserve_workspace(scratch)?;
    let mut row = buffer(nr)?;
    let mut col = buffer(nc)?;
    row.extend_from_slice(margin(heap, rows, "invalid argument 'r'")?.0);
    col.extend_from_slice(margin(heap, columns, "invalid argument 'c'")?.0);
    let mut fact = buffer(nf)?;
    for i in 0..nf {
        if i.is_multiple_of(4096) {
            heap.check_numerical_limits()?;
        }
        fact.push(r_math::special::gamma::lgammafn_with_warnings(
            i as f64 + 1.,
            &mut heap.math.warnings,
        ));
    }
    let mut work = buffer(nc)?;
    work.resize(nc, 0);
    let mut out = buffer(n)?;
    let dims = roots.protect(heap.alloc(RObject::Integer(vec![nr as i32, nc as i32])));
    let tag = roots.protect(heap.alloc(RObject::Symbol {
        name: interner.intern_symbol("dim"),
        value: ValueId::UNBOUND,
        internal: ValueId::NIL,
    }));
    let attr = roots.protect(heap.alloc(RObject::Pairlist {
        car: dims,
        cdr: ValueId::NIL,
        tag,
    }));
    import_random_seed(heap, interner, caller_env)?;
    for _ in 0..n {
        heap.check_numerical_limits()?;
        let mut matrix = buffer(cells)?;
        matrix.resize(cells, 0);
        rcont2(
            &mut || heap.rng.unif(),
            nr,
            nc,
            &row,
            &col,
            total,
            &fact,
            &mut work,
            &mut matrix,
        );
        let id = roots.protect(heap.alloc(RObject::Integer(matrix)));
        heap.get_mut(id).ok_or_else(too_large)?.attrib = attr;
        out.push(id);
    }
    sync_random_seed(heap, interner, caller_env);
    Ok(heap.alloc(RObject::List(out)))
}
