//! QR decomposition and SVD kernels exactly as GNU's LINPACK dqrdc2 and
//! LAPACK GEQP3 arrange them — the packed reflector layout, column
//! pivoting, reflector application and triangular coefficient solve, plus
//! the faer-backed singular value decomposition.

use crate::matrix_madd as blas_madd;
use faer::c64;
use r_core::attrib::get_attrib;
use r_core::eval::{EvalError, EvalResult, RSignal, force_if_promise};
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::{RComplex, RObject};
use r_core::prim::eval_args;
use r_core::prim::{copy_with_attrib, logical_or_na, named_list, string_operand, vector_length};

fn c(z: RComplex) -> c64 {
    c64::new(z.r, z.i)
}

fn rc(z: c64) -> RComplex {
    RComplex { r: z.re, i: z.im }
}

// --- BLAS helpers (real) ---

fn daxpy(da: f64, dx: &[f64], dy: &mut [f64]) {
    if da == 0.0 {
        return;
    }
    for (y, &x) in dy.iter_mut().zip(dx.iter()) {
        *y = blas_madd(da, x, *y);
    }
}

pub(crate) fn ddot(dx: &[f64], dy: &[f64]) -> f64 {
    let mut sum = 0.0f64;
    for (&x, &y) in dx.iter().zip(dy.iter()) {
        sum = blas_madd(x, y, sum);
    }
    sum
}

fn dscal(da: f64, dx: &mut [f64]) {
    if da == 1.0 {
        return;
    }
    for x in dx.iter_mut() {
        *x *= da;
    }
}

pub(crate) fn dnrm2(x: &[f64]) -> f64 {
    // Reference BLAS 3.9+ safe-scaled Euclidean norm exactly as the
    // oracle's bundled BLAS arranges. Ordinary magnitudes accumulate the
    // raw squares in order in `amed`; the tiny/huge accumulators only
    // participate for values outside the unscaling thresholds.
    let tsml = 2f64.powi(-511);
    let tbig = 2f64.powi(486);
    let ssml = 2f64.powi(537);
    let sbig = 2f64.powi(-538);
    // A vectorized range test avoids branching in the dependency
    // chain of the ordinary norm. Preserve the scaled path for extremes.
    if x.len() >= 64 && ordinary_norm_range(x) {
        return ddot(x, x).sqrt();
    }
    let mut notbig = true;
    let mut asml = 0.0f64;
    let mut amed = 0.0f64;
    let mut abig = 0.0f64;
    for &xi in x {
        let ax = xi.abs();
        if ax > tbig {
            abig = blas_madd(ax * sbig, ax * sbig, abig);
            notbig = false;
        } else if ax < tsml {
            if notbig {
                asml = blas_madd(ax * ssml, ax * ssml, asml);
            }
        } else {
            amed = blas_madd(ax, ax, amed);
        }
    }
    let (scale, sumsq) = if abig > 0.0 {
        if amed > 0.0 || amed.is_nan() {
            abig += (amed * sbig) * sbig;
        }
        (1.0 / sbig, abig)
    } else if asml > 0.0 {
        if amed > 0.0 || amed.is_nan() {
            let amed_root = amed.sqrt();
            let asml_root = asml.sqrt() / ssml;
            let (ymin, ymax) = if asml_root > amed_root {
                (amed_root, asml_root)
            } else {
                (asml_root, amed_root)
            };
            (1.0, ymax * ymax * (1.0 + (ymin / ymax) * (ymin / ymax)))
        } else {
            (1.0 / ssml, asml)
        }
    } else {
        (1.0, amed)
    };
    scale * sumsq.sqrt()
}

fn ordinary_norm_range(x: &[f64]) -> bool {
    // Positive IEEE magnitudes sort in bit order. One unsigned range
    // check covers both scaling thresholds, infinities and NaNs.
    const LOW: u64 = (1023 - 511) << 52;
    const HIGH: u64 = (1023 + 486) << 52;
    !x.iter().fold(false, |outside, v| {
        let magnitude = v.abs().to_bits();
        outside | ((magnitude != 0) & (magnitude.wrapping_sub(LOW) > HIGH - LOW))
    })
}

// Adjacent columns are independent. Interleave their sums in the same
// order as four ddot calls, retaining safe scaling for extreme magnitudes.
fn column_norms(x: &[f64], stride: usize, n: usize, norms: &mut [f64]) {
    let mut j = 0;
    if n >= 64 {
        while j + 4 <= norms.len() {
            let cols: [&[f64]; 4] = std::array::from_fn(|k| {
                let start = (j + k) * stride;
                &x[start..start + n]
            });
            if cols.iter().all(|v| ordinary_norm_range(v)) {
                let mut sums = [0.; 4];
                let [a, b, c, d] = cols;
                for (((&x, &y), &z), &w) in a.iter().zip(b).zip(c).zip(d) {
                    for (sum, v) in sums.iter_mut().zip([x, y, z, w]) {
                        *sum = blas_madd(v, v, *sum);
                    }
                }
                norms[j..j + 4].copy_from_slice(&sums.map(f64::sqrt));
            } else {
                norms[j..j + 4].copy_from_slice(&cols.map(dnrm2));
            }
            j += 4;
        }
    }
    for (k, norm) in norms.iter_mut().enumerate().skip(j) {
        *norm = dnrm2(&x[k * stride..k * stride + n]);
    }
}

// --- dqrdc2: LINPACK QR with limited column pivoting ---

#[allow(clippy::too_many_arguments)] // parameter list mirrors LINPACK dqrdc2 signature
pub(crate) fn dqrdc2_impl(
    x: &mut [f64],
    ldx: usize,
    n: usize,
    p: usize,
    tol: f64,
    k: &mut i32,
    qraux: &mut [f64],
    jpvt: &mut [i32],
    work: &mut [f64],
) {
    if n > 0 {
        column_norms(x, ldx, n, &mut qraux[..p]);
        for j in 0..p {
            let norm = qraux[j];
            work[j] = norm;
            work[p + j] = norm;
            if work[p + j] == 0.0 {
                work[p + j] = 1.0;
            }
        }
    }

    let lup = if n < p { n } else { p };
    let mut k_val = p + 1usize;

    let mut l: usize = 0;
    while l < lup {
        loop {
            if l + 1 >= k_val || qraux[l] >= work[p + l] * tol {
                break;
            }
            for i in 0..n {
                let t = x[i + l * ldx];
                for j in l..(p - 1) {
                    x[i + j * ldx] = x[i + (j + 1) * ldx];
                }
                x[i + (p - 1) * ldx] = t;
            }
            let tmp_jpvt = jpvt[l];
            let tmp_qraux = qraux[l];
            let tmp_work1 = work[l];
            let tmp_work2 = work[p + l];
            for j in l..(p - 1) {
                jpvt[j] = jpvt[j + 1];
                qraux[j] = qraux[j + 1];
                work[j] = work[j + 1];
                work[p + j] = work[p + j + 1];
            }
            jpvt[p - 1] = tmp_jpvt;
            qraux[p - 1] = tmp_qraux;
            work[p - 1] = tmp_work1;
            work[2 * p - 1] = tmp_work2;
            k_val -= 1;
        }

        if l + 1 != n {
            // At step zero the entire column is unchanged, and its norm
            // has moved with it through any pivot rotations above.
            let nrmxl = if l == 0 {
                qraux[0]
            } else {
                dnrm2(&x[l + l * ldx..l * ldx + n])
            };
            if nrmxl != 0.0 {
                let signed_norm = if x[l + l * ldx] != 0.0 {
                    nrmxl.copysign(x[l + l * ldx])
                } else {
                    nrmxl
                };
                dscal(
                    1.0 / signed_norm,
                    &mut x[l + l * ldx..l + l * ldx + (n - l)],
                );
                x[l + l * ldx] += 1.0;

                if p > l + 1 {
                    // Independent columns share the same reflector. Form
                    // four dot products together, without reassociating
                    // any individual sum or changing its FMA policy.
                    let start = l + l * ldx;
                    let mut j = l + 1;
                    while j + 1 < p {
                        let (head, targets) = x.split_at_mut(j * ldx);
                        let reflector = &head[start..start + n - l];
                        // Pair or triple at the right edge still shares the
                        // reflector. Ignore the unused lanes on writeback.
                        let width = (p - j).min(4);
                        let [a, b, c, d] = std::array::from_fn(|k| {
                            let start = k.min(width - 1) * ldx;
                            &targets[start + l..start + n]
                        });
                        let mut sums = [0.0; 4];
                        for (r, &v) in reflector.iter().enumerate() {
                            sums[0] = blas_madd(v, a[r], sums[0]);
                            sums[1] = blas_madd(v, b[r], sums[1]);
                            sums[2] = blas_madd(v, c[r], sums[2]);
                            sums[3] = blas_madd(v, d[r], sums[3]);
                        }
                        for (k, sum) in sums.into_iter().take(width).enumerate() {
                            daxpy(
                                -sum / reflector[0],
                                reflector,
                                &mut targets[k * ldx + l..k * ldx + n],
                            );
                        }
                        j += width;
                    }
                    for col in j..p {
                        let (head, tail) = x.split_at_mut(l + col * ldx);
                        let reflector = &head[start..start + n - l];
                        let target = &mut tail[..n - l];
                        let t = -ddot(reflector, target) / reflector[0];
                        daxpy(t, reflector, target);
                    }
                    for j in (l + 1)..p {
                        if qraux[j] != 0.0 {
                            let tt = 1.0 - (x[l + j * ldx] / qraux[j]).powi(2);
                            let tt = tt.max(0.0);
                            if tt.abs() >= 1e-6 {
                                qraux[j] *= tt.sqrt();
                            } else {
                                qraux[j] =
                                    dnrm2(&x[l + 1 + j * ldx..l + 1 + j * ldx + (n - l - 1)]);
                                work[j] = qraux[j];
                            }
                        }
                    }
                }

                qraux[l] = x[l + l * ldx];
                x[l + l * ldx] = -signed_norm;
            }
        }
        l += 1;
    }

    let rank = if k_val - 1 < n { k_val - 1 } else { n };
    *k = rank as i32;
}

// Unblocked real DGEQP3. Pinned GNU src/modules/lapack/dlapack.f
// (bac583951b728e97b9786804d3b4081f0fe18df5), DLAQP2 with OFFSET=0.
// This preserves the unblocked arithmetic order; large blocked panels
// can round differently. See docs/license-provenance.md for LAPACK.
fn dgeqp3(
    heap: &Heap,
    a: &mut [f64],
    rows: usize,
    tau: &mut [f64],
    pivot: &mut [i32],
) -> Result<(), EvalError> {
    let cols = pivot.len();
    let mut norms = Vec::new();
    norms
        .try_reserve_exact(cols)
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    for col in a.chunks_exact(rows) {
        let norm = dnrm2(col);
        norms.push((norm, norm));
    }
    let threshold = (f64::EPSILON * 0.5).sqrt();
    for (j, t) in tau.iter_mut().enumerate() {
        heap.check_numerical_limits()?;
        let mut best = j;
        for k in j + 1..cols {
            if norms[k].0 > norms[best].0 {
                best = k;
            }
        }
        if j != best {
            for i in 0..rows {
                a.swap(i + j * rows, i + best * rows);
            }
            pivot.swap(j, best);
            norms.swap(j, best);
        }
        let (packed, trailing) = a.split_at_mut((j + 1) * rows);
        let v = &mut packed[j * rows + j..];
        let (beta, factor) = crate::eigen::real_reflector(v);
        v[0] = beta;
        *t = factor;
        for (column, (partial, original)) in
            trailing.chunks_exact_mut(rows).zip(&mut norms[j + 1..])
        {
            let Some((head, tail)) = column[j..].split_first_mut() else {
                continue;
            };
            if factor != 0.0 {
                // DLARF1F computes the tail dot first, then adds the
                // implicit 1's contribution. Summing head first changes
                // even the direction of the last reflector on aliases.
                let w = ddot(tail, &v[1..]) + *head;
                *head = blas_madd(-factor, w, *head);
                daxpy(-factor * w, &v[1..], tail);
            }
            if *partial != 0.0 {
                let ratio = head.abs() / *partial;
                let remaining = blas_madd(-ratio, ratio, 1.0).max(0.0);
                if remaining * (*partial / *original).powi(2) <= threshold {
                    *partial = dnrm2(tail);
                    *original = *partial;
                } else {
                    *partial *= remaining.sqrt();
                }
            }
        }
    }
    Ok(())
}

// --- complex stable norms ---

/// Stable complex 2-norm exactly as LAPACK's scaled accumulation arranges.
fn znrm2(x: &[c64]) -> f64 {
    let mut ssq = 0.0f64;
    let mut scale = 0.0f64;
    for &xi in x {
        let m = xi.norm();
        if m != 0.0 {
            if scale < m {
                ssq = 1.0 + ssq * (scale / m).powi(2);
                scale = m;
            } else {
                ssq += (m / scale).powi(2);
            }
        }
    }
    scale * ssq.sqrt()
}

// --- complex GEQP3 ---

/// Column-pivoted Householder QR exactly as LAPACK's unblocked GEQP3
/// arranges: earliest-largest tail-norm pivoting, reflectors packed below
/// the diagonal with the tau values stored in qraux.
fn geqp3(a: &mut [c64], m: usize, p: usize) -> (Vec<c64>, Vec<i32>) {
    let rank = m.min(p);
    let mut pivot: Vec<i32> = (1..=p as i32).collect();
    let mut taus = vec![c64::new(0.0, 0.0); rank];
    for j in 0..rank {
        // Earliest largest stable tail norm among remaining columns.
        let mut best = j;
        let mut best_norm = -1.0f64;
        for col in j..p {
            let nrm = znrm2(&a[j + col * m..(col + 1) * m]);
            if nrm > best_norm {
                best_norm = nrm;
                best = col;
            }
        }
        if best != j {
            for i in 0..m {
                a.swap(i + j * m, i + best * m);
            }
            pivot.swap(j, best);
        }
        let alpha = a[j + j * m];
        let xnorm = znrm2(&a[j + 1 + j * m..(j + 1) * m]);
        if xnorm == 0.0 && alpha.im == 0.0 {
            taus[j] = c64::new(0.0, 0.0);
            continue;
        }
        let mut alpha = alpha;
        let mut xnorm = xnorm;
        let mut rescale_count = 0u32;
        // Subnormal rescaling exactly as LAPACK's larfg arranges — scale
        // the tail up, build the reflector, scale beta back down.
        let safmin = f64::MIN_POSITIVE;
        let mut beta = -xnorm.hypot(alpha.norm()).copysign(alpha.re);
        while beta.abs() < safmin && xnorm > 0.0 {
            rescale_count += 1;
            let inv = 1.0 / safmin;
            alpha = c64::new(alpha.re * inv, alpha.im * inv);
            xnorm *= inv;
            beta = -xnorm.hypot(alpha.norm()).copysign(alpha.re);
        }
        let tau = (beta - alpha) / beta;
        taus[j] = tau;
        let denom = alpha - beta;
        for i in (j + 1)..m {
            let v = a[i + j * m];
            a[i + j * m] = if rescale_count > 0 {
                v * (1.0 / safmin).powi(rescale_count as i32) / denom
            } else {
                v / denom
            };
        }
        let mut beta_out = c64::new(beta, 0.0);
        for _ in 0..rescale_count {
            beta_out *= safmin;
        }
        a[j + j * m] = beta_out;
        // Apply H^H to the remaining columns.
        for col in (j + 1)..p {
            let mut s = a[j + col * m];
            for i in (j + 1)..m {
                s += a[i + j * m].conj() * a[i + col * m];
            }
            let s = tau.conj() * s;
            a[j + col * m] -= s;
            for i in (j + 1)..m {
                a[i + col * m] -= a[i + j * m] * s;
            }
        }
    }
    (taus, pivot)
}

// --- attribute helpers ---

pub(crate) fn dims_of(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
) -> Option<Vec<usize>> {
    get_attrib(heap, interner, value, "dim").and_then(|d| match heap.object(d) {
        Some(RObject::Integer(v)) => Some(v.iter().map(|e| (*e).max(0) as usize).collect()),
        Some(RObject::Real(v)) => Some(v.iter().map(|e| (*e).max(0.0) as usize).collect()),
        _ => None,
    })
}

pub(crate) fn stamp_dim(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: ValueId,
    r: usize,
    c2: usize,
) -> Result<ValueId, RSignal> {
    let dim_id = heap.alloc(RObject::Integer(vec![r as i32, c2 as i32]));
    copy_with_attrib(heap, interner, id, "dim", dim_id).map_err(RSignal::from)
}

fn finite_err(arg: u32) -> RSignal {
    EvalError::Condition(format!("NA/NaN/Inf in foreign function call (arg {arg})")).into()
}

/// Pre-allocation admission exactly as the workspace's memory discipline
/// arranges — checked element counts, the heap's payload projection
/// refused when it would exceed the configured cap.
pub(crate) fn admit_alloc(heap: &Heap, elems: usize, elem_bytes: usize) -> Result<(), RSignal> {
    if elems > (isize::MAX as usize) / elem_bytes.max(1) {
        return Err(EvalError::Condition("allocation is too large".to_string()).into());
    }
    if let Some(cap) = heap.limits.memory_cap_bytes {
        let projected = heap
            .payload_bytes()
            .saturating_add(elems.saturating_mul(elem_bytes));
        if projected > cap {
            return Err(EvalError::Condition("memory limit exceeded".to_string()).into());
        }
    }
    Ok(())
}

fn matrix_arg_err() -> RSignal {
    EvalError::Condition("matrix argument expected".to_string()).into()
}

/// Validated two-dimensional shape exactly as GNU's foreign-call argument
/// checking arranges — the dim attribute must be a consistent pair whose
/// product is the vector length and whose extents fit nonnegative i32.
fn matrix_shape(
    heap: &Heap,
    interner: &SymbolInterner,
    x: ValueId,
) -> Result<(usize, usize), RSignal> {
    let dims = dims_of(heap, interner, x).unwrap_or_default();
    if dims.len() != 2 {
        return Err(matrix_arg_err());
    }
    let (m, p) = (dims[0], dims[1]);
    if m > i32::MAX as usize || p > i32::MAX as usize {
        return Err(matrix_arg_err());
    }
    let len = vector_length(heap, x).unwrap_or(0);
    if m.checked_mul(p) != Some(len) {
        return Err(matrix_arg_err());
    }
    Ok((m, p))
}

// --- .qr_factor(x, tol, lapack) ---

pub fn qr_factor_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 3)?;
    let x = force_if_promise(heap, interner, operands[0])?;
    let tol_v = force_if_promise(heap, interner, operands[1])?;
    let tol = match heap.object(tol_v) {
        Some(RObject::Real(v)) if !v.is_empty() => v[0],
        Some(RObject::Integer(v)) if !v.is_empty() => v[0] as f64,
        _ => 0.0,
    };
    let lapack = logical_or_na(heap, operands[2]).unwrap_or(false);
    let (n, p) = matrix_shape(heap, interner, x)?;
    admit_alloc(heap, n.saturating_mul(p), 16)?;
    let is_complex = matches!(heap.object(x), Some(RObject::Complex(_)));
    if !is_complex {
        if lapack && n == 0 {
            return Err(
                EvalError::TypeError("BLAS/LAPACK routine 'DGEQP3' gave error code -4").into(),
            );
        }
        let aux_len = if lapack { n.min(p) } else { p };
        // Both decompositions need two real work arrays per column.
        // Check them together with the packed output, tau and pivot,
        // including zero-extent shapes before allocating by column count.
        let bytes = n
            .saturating_mul(p)
            .saturating_add(aux_len)
            .saturating_mul(size_of::<f64>())
            .saturating_add(p.saturating_mul(2 * size_of::<f64>() + size_of::<i32>()));
        admit_alloc(heap, bytes, 1)?;
        let mut data: Vec<f64> = match heap.object(x) {
            Some(RObject::Real(v)) => v.clone(),
            Some(RObject::Integer(v)) | Some(RObject::Logical(v)) => {
                v.iter().map(|e| *e as f64).collect()
            }
            _ => return Err(matrix_arg_err()),
        };
        if data.iter().fold(false, |bad, v| bad | !v.is_finite()) {
            return Err(finite_err(1));
        }
        if !lapack && !tol.is_finite() {
            return Err(finite_err(5));
        }
        let mut qraux = vec![0.0f64; aux_len];
        let mut jpvt: Vec<i32> = (1..=p as i32).collect();
        let rank = if lapack {
            dgeqp3(heap, &mut data, n, &mut qraux, &mut jpvt)?;
            aux_len as i32
        } else {
            let mut rank = 0;
            if p > 0 && n > 0 {
                let mut work = vec![0.0f64; 2 * p];
                dqrdc2_impl(
                    &mut data, n, n, p, tol, &mut rank, &mut qraux, &mut jpvt, &mut work,
                );
            }
            rank
        };
        // This packed matrix has no aliases. Install its dimensions
        // directly so setting the attribute does not copy the entire QR.
        let dim = heap.alloc(RObject::Integer(vec![n as i32, p as i32]));
        let tag = heap.install_symbol_object(
            interner.intern_symbol("dim"),
            ValueId::UNBOUND,
            ValueId::UNBOUND,
        );
        let attrib = heap.alloc(RObject::Pairlist {
            car: dim,
            cdr: ValueId::NIL,
            tag,
        });
        let qr_id = heap.alloc(RObject::Real(data));
        if let Some(slot) = heap.get_mut(qr_id) {
            slot.attrib = attrib;
        }
        let rank_id = heap.alloc(RObject::Integer(vec![rank]));
        let aux_id = heap.alloc(RObject::Real(qraux));
        let pivot_id = heap.alloc(RObject::Integer(jpvt));
        return named_list(
            heap,
            interner,
            vec![
                ("qr", qr_id),
                ("rank", rank_id),
                ("qraux", aux_id),
                ("pivot", pivot_id),
            ],
        );
    }
    let Some(RObject::Complex(values)) = heap.object(x) else {
        return Err(matrix_arg_err());
    };
    let mut data: Vec<c64> = values.iter().map(|z| c(*z)).collect();
    if data.iter().any(|z| !z.re.is_finite() || !z.im.is_finite()) {
        return Err(finite_err(1));
    }
    let rank = n.min(p);
    let (taus, jpvt) = if p > 0 && n > 0 {
        geqp3(&mut data, n, p)
    } else {
        (vec![c64::new(0.0, 0.0); rank], (1..=p as i32).collect())
    };
    let qr_id = heap.alloc(RObject::Complex(data.iter().map(|z| rc(*z)).collect()));
    let qr_id = stamp_dim(heap, interner, qr_id, n, p)?;
    let rank_id = heap.alloc(RObject::Integer(vec![rank as i32]));
    let aux_id = heap.alloc(RObject::Complex(taus.iter().map(|z| rc(*z)).collect()));
    let pivot_id = heap.alloc(RObject::Integer(jpvt));
    named_list(
        heap,
        interner,
        vec![
            ("qr", qr_id),
            ("rank", rank_id),
            ("qraux", aux_id),
            ("pivot", pivot_id),
        ],
    )
}

// --- reflector application ---

/// LINPACK reflector application exactly as dqrsl arranges — trans=false
/// applies Q in reverse reflector order, trans=true applies Q' ascending.
pub(crate) fn linpack_apply(
    packed: &[f64],
    n: usize,
    aux: &[f64],
    k: usize,
    b: &mut [f64],
    trans: bool,
) {
    if n == 0 {
        return;
    }
    let ju = if k < n.saturating_sub(1) {
        k
    } else {
        n.saturating_sub(1)
    };
    if ju == 0 {
        return;
    }
    let ldx = n;
    let step = |j: usize, b: &mut [f64]| {
        if aux[j] == 0.0 {
            return;
        }
        // v[0] = aux[j], tail rows j+1..n of packed column j.
        let v0 = aux[j];
        let mut acc = v0 * b[j];
        for i in (j + 1)..n {
            acc = blas_madd(packed[i + j * ldx], b[i], acc);
        }
        let t = -acc / v0;
        b[j] = blas_madd(t, v0, b[j]);
        for i in (j + 1)..n {
            b[i] = blas_madd(t, packed[i + j * ldx], b[i]);
        }
    };
    if trans {
        for j in 0..ju {
            step(j, b);
        }
    } else {
        for jj in 0..ju {
            step(ju - 1 - jj, b);
        }
    }
}

/// LAPACK reflector application over c64 — trans=true applies Q^H
/// ascending with conj(tau), trans=false applies Q descending with tau.
fn lapack_apply(packed: &[c64], m: usize, aux: &[c64], b: &mut [c64], trans: bool) {
    let ntau = aux.len().min(m);
    let step = |j: usize, b: &mut [c64]| {
        let tau = aux[j];
        if tau.re == 0.0 && tau.im == 0.0 {
            return;
        }
        let mut acc = b[j];
        for i in (j + 1)..m {
            acc += packed[i + j * m].conj() * b[i];
        }
        let factor = if trans { tau.conj() } else { tau };
        let s = factor * acc;
        b[j] -= s;
        for i in (j + 1)..m {
            b[i] -= packed[i + j * m] * s;
        }
    };
    if trans {
        for j in 0..ntau {
            step(j, b);
        }
    } else {
        for jj in 0..ntau {
            step(ntau - 1 - jj, b);
        }
    }
}

/// Upper-triangular backsolve over the packed R exactly as dqrcf's solve
/// arranges — real LINPACK path, b holding qty on entry.
pub(crate) fn linpack_backsolve(
    packed: &[f64],
    n: usize,
    k: usize,
    b: &mut [f64],
) -> Result<(), usize> {
    let ldx = n;
    for jj in 0..k {
        let j = k - 1 - jj;
        let d = packed[j + j * ldx];
        if d == 0.0 {
            return Err(j + 1);
        }
        b[j] /= d;
        if j != 0 {
            let t = -b[j];
            for i in 0..j {
                b[i] = blas_madd(t, packed[i + j * ldx], b[i]);
            }
        }
    }
    Ok(())
}

/// Mutable work arrays for GNU base's registered dqrdc2 entry point.
/// Pivot and scratch arrays are returned to the caller, including any
/// untouched suffix. No workspace is allocated by the kernel.
pub struct LinpackWork<'a> {
    pub aux: &'a mut [f64],
    pub pivot: &'a mut [i32],
    pub work: &'a mut [f64],
}

pub fn linpack_factor(
    x: &mut [f64],
    ldx: usize,
    n: usize,
    p: usize,
    tol: f64,
    buffers: LinpackWork<'_>,
) -> Result<i32, EvalError> {
    if n > ldx
        || p > i32::MAX as usize
        || ldx.saturating_mul(p) > x.len()
        || buffers.aux.len() < p
        || buffers.pivot.len() < p
        || buffers.work.len() < p.saturating_mul(2)
    {
        return Err(EvalError::TypeError("invalid dimensions in 'dqrdc2'"));
    }
    let mut rank = 0;
    dqrdc2_impl(
        x,
        ldx,
        n,
        p,
        tol,
        &mut rank,
        buffers.aux,
        buffers.pivot,
        buffers.work,
    );
    Ok(rank)
}

/// The five jobs in src/appl/dqrutl.f. Coefficients, residuals and
/// fitted values alias the caller's y with the Q'y work array.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LinpackJob {
    Qy,
    Qty,
    Coefficients,
    Residuals,
    Fitted,
}

pub struct LinpackQr<'a> {
    pub packed: &'a [f64],
    pub n: usize,
    pub k: usize,
    pub aux: &'a [f64],
}

impl LinpackQr<'_> {
    /// Return dqrsl's last info value. For zero right-hand sides the
    /// Fortran loop makes no call and leaves the supplied info untouched.
    pub fn apply(
        &self,
        heap: &Heap,
        job: LinpackJob,
        ny: usize,
        y: &mut [f64],
        output: &mut [f64],
    ) -> Result<Option<i32>, EvalError> {
        let Self { packed, n, k, aux } = *self;
        let width = if job == LinpackJob::Coefficients {
            k
        } else {
            n
        };
        if k > n
            || k > i32::MAX as usize
            || n.saturating_mul(k) > packed.len()
            || k > aux.len()
            || n.saturating_mul(ny) > y.len()
            || width.saturating_mul(ny) > output.len()
        {
            return Err(EvalError::TypeError("invalid dimensions in QR application"));
        }
        if n == 0 || ny == 0 {
            return Ok(None);
        }
        if width == 0 {
            return Ok(Some(0));
        }
        let mut info = 0;
        for (rhs, result) in y
            .chunks_exact_mut(n)
            .zip(output.chunks_exact_mut(width))
            .take(ny)
        {
            heap.check_numerical_limits()?;
            // dqrsl's ju == 0 branch writes only element one of each
            // output buffer, including the rank-zero reflector case.
            if n == 1 || k == 0 {
                match job {
                    LinpackJob::Coefficients if packed[0] == 0.0 => info = 1,
                    LinpackJob::Coefficients => result[0] = rhs[0] / packed[0],
                    LinpackJob::Residuals => result[0] = 0.0,
                    _ => result[0] = rhs[0],
                }
                continue;
            }
            match job {
                LinpackJob::Qy | LinpackJob::Qty => {
                    result.copy_from_slice(rhs);
                    linpack_apply(packed, n, aux, k, result, job == LinpackJob::Qty);
                }
                LinpackJob::Coefficients => {
                    linpack_apply(packed, n, aux, k, rhs, true);
                    result.copy_from_slice(&rhs[..k]);
                    if let Err(diagonal) = linpack_backsolve(packed, n, k, result) {
                        info = diagonal as i32;
                    }
                }
                LinpackJob::Residuals | LinpackJob::Fitted => {
                    linpack_apply(packed, n, aux, k, rhs, true);
                    result.copy_from_slice(rhs);
                    if job == LinpackJob::Residuals {
                        result[..k].fill(0.0);
                    } else {
                        result[k..].fill(0.0);
                    }
                    linpack_apply(packed, n, aux, k, result, false);
                }
            }
        }
        Ok(Some(info))
    }
}

/// Vector-valued result of GNU's registered `Cdqrls` routine. Layouts are
/// column-major exactly as Fortran dqrls arranges; coefficients
/// remain in pivoted order here because lm.fit performs the user-facing
/// inverse permutation at R level.
#[derive(Debug, Clone)]
pub struct CdqrlsData {
    pub qr: Vec<f64>,
    pub coefficients: Vec<f64>,
    pub residuals: Vec<f64>,
    pub effects: Vec<f64>,
    pub rank: i32,
    pub pivot: Vec<i32>,
    pub qraux: Vec<f64>,
    pub pivoted: bool,
}

/// LINPACK dqrls over the already validated real payload. `x` is n×p and
/// every right-hand side occupies one n-row column of `y`; both use
/// column-major storage. This is the numerical core of stats' registered
/// Cdqrls symbol, not merely a nearby QR decomposition: rank truncation,
/// pivot order, residuals, and Q'y effects all follow dqrls(job=1110).
pub fn cdqrls_data(x: &[f64], n: usize, p: usize, y: &[f64], ny: usize, tol: f64) -> CdqrlsData {
    let mut qr = x.to_vec();
    let mut qraux = vec![0.0; p];
    let mut pivot: Vec<i32> = (1..=p as i32).collect();
    let mut work = vec![0.0; 2 * p];
    let mut rank = 0i32;
    dqrdc2_impl(
        &mut qr, n, n, p, tol, &mut rank, &mut qraux, &mut pivot, &mut work,
    );
    let k = rank.max(0) as usize;

    let mut coefficients = vec![0.0; p * ny];
    let mut residuals = y.to_vec();
    let mut effects = y.to_vec();
    if k > 0 {
        for col in 0..ny {
            // Use the result columns as scratch space. The effects start
            // as y, and the trailing coefficients stay zero for a short rank.
            let range = col * n..(col + 1) * n;
            let qty = &mut effects[range.clone()];
            linpack_apply(&qr, n, &qraux, k, qty, true);
            let b = &mut coefficients[col * p..col * p + k];
            b.copy_from_slice(&qty[..k]);
            let _ = linpack_backsolve(&qr, n, k, b);

            // Reverse the reflectors on the tail of Q'y (dqrsl job 1110).
            let rsd = &mut residuals[range];
            rsd[..k].fill(0.0);
            rsd[k..].copy_from_slice(&qty[k..]);
            linpack_apply(&qr, n, &qraux, k, rsd, false);
        }
    }
    let pivoted = pivot
        .iter()
        .enumerate()
        .any(|(index, value)| *value != index as i32 + 1);
    CdqrlsData {
        qr,
        coefficients,
        residuals,
        effects,
        rank,
        pivot,
        qraux,
        pivoted,
    }
}

fn lapack_backsolve(packed: &[c64], m: usize, k: usize, b: &mut [c64]) -> Result<(), ()> {
    for jj in 0..k {
        let j = k - 1 - jj;
        let d = packed[j + j * m];
        if d.re == 0.0 && d.im == 0.0 {
            return Err(());
        }
        b[j] /= d;
        if j != 0 {
            let t = -b[j];
            for i in 0..j {
                b[i] += packed[i + j * m] * t;
            }
        }
    }
    Ok(())
}

// --- .qr_apply(packed, aux, k, y, mode, lapack) ---

pub fn qr_apply_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 6)?;
    let packed_v = force_if_promise(heap, interner, operands[0])?;
    let aux_v = force_if_promise(heap, interner, operands[1])?;
    let k_v = force_if_promise(heap, interner, operands[2])?;
    let k = match heap.object(k_v) {
        Some(RObject::Integer(v)) if !v.is_empty() => v[0].max(0) as usize,
        Some(RObject::Real(v)) if !v.is_empty() => v[0].max(0.0) as usize,
        _ => 0,
    };
    let y = force_if_promise(heap, interner, operands[3])?;
    let mode_v = force_if_promise(heap, interner, operands[4])?;
    let mode = string_operand(heap, interner, mode_v).unwrap_or_default();
    if mode != "qy" && mode != "qty" && mode != "coef" {
        return Err(EvalError::Condition("invalid mode for QR application".to_string()).into());
    }
    let lapack = logical_or_na(heap, operands[5]).unwrap_or(false);
    let (m, p) = matrix_shape(heap, interner, packed_v)?;
    if k > m.min(p) {
        return Err(EvalError::Condition(
            "rank exceeds the factorization's dimensions".to_string(),
        )
        .into());
    }
    let packed_complex = matches!(heap.object(packed_v), Some(RObject::Complex(_)));
    let packed_numeric = matches!(
        heap.object(packed_v),
        Some(RObject::Real(_))
            | Some(RObject::Integer(_))
            | Some(RObject::Logical(_))
            | Some(RObject::Complex(_))
    );
    if !packed_numeric {
        return Err(matrix_arg_err());
    }
    let aux_len = vector_length(heap, aux_v).unwrap_or(0);
    let aux_numeric = matches!(
        heap.object(aux_v),
        Some(RObject::Real(_))
            | Some(RObject::Integer(_))
            | Some(RObject::Logical(_))
            | Some(RObject::Complex(_))
    );
    let want_aux = if lapack || packed_complex {
        m.min(p)
    } else {
        p
    };
    if !aux_numeric || aux_len != want_aux {
        return Err(EvalError::Condition(
            "qraux length inconsistent with the factorization".to_string(),
        )
        .into());
    }
    // RHS shape: vector or matrix with m rows, itself numeric exactly as
    // GNU's argument validation arranges.
    let y_numeric = matches!(
        heap.object(y),
        Some(RObject::Real(_))
            | Some(RObject::Integer(_))
            | Some(RObject::Logical(_))
            | Some(RObject::Complex(_))
    );
    if !y_numeric {
        return Err(EvalError::Condition("'y' must be numeric".to_string()).into());
    }
    let ydims = dims_of(heap, interner, y);
    let (ny, is_matrix) = match &ydims {
        Some(d) if d.len() == 2 => {
            if d[0] != m {
                return Err(EvalError::Condition(
                    "'qr' and 'y' must have the same number of rows".to_string(),
                )
                .into());
            }
            if d[0].checked_mul(d[1]) != vector_length(heap, y) {
                return Err(matrix_arg_err());
            }
            (d[1], true)
        }
        _ => (1, false),
    };
    if !is_matrix && vector_length(heap, y).unwrap_or(0) != m {
        return Err(EvalError::Condition(
            "'qr' and 'y' must have the same number of rows".to_string(),
        )
        .into());
    }
    let y_complex = matches!(heap.object(y), Some(RObject::Complex(_)));
    if packed_complex && !y_complex {
        return Err(EvalError::Condition("'b' must be a complex matrix".to_string()).into());
    }
    let complex_out = packed_complex || y_complex;
    let out_cols = if mode == "coef" { p } else { m };
    admit_alloc(heap, out_cols.saturating_mul(ny), 16)?;

    // Column extraction over c64 lanes — the numeric-only validation
    // above means every lane below is reachable numeric data.
    let get_col = |obj: ValueId, col: usize| -> Vec<c64> {
        match heap.object(obj) {
            Some(RObject::Complex(v)) => (0..m).map(|i| c(v[i + col * m])).collect(),
            Some(RObject::Real(v)) => (0..m).map(|i| c64::new(v[i + col * m], 0.0)).collect(),
            Some(RObject::Integer(v)) => (0..m)
                .map(|i| c64::new(v[i + col * m] as f64, 0.0))
                .collect(),
            Some(RObject::Logical(v)) => (0..m)
                .map(|i| c64::new(v[i + col * m] as f64, 0.0))
                .collect(),
            _ => vec![c64::new(0.0, 0.0); m],
        }
    };

    if !lapack && !packed_complex {
        // LINPACK real path.
        let packed: Vec<f64> = match heap.object(packed_v) {
            Some(RObject::Real(v)) => v.clone(),
            _ => return Err(matrix_arg_err()),
        };
        let aux: Vec<f64> = match heap.object(aux_v) {
            Some(RObject::Real(v)) => v.clone(),
            Some(RObject::Integer(v)) => v.iter().map(|e| *e as f64).collect(),
            _ => {
                return Err(EvalError::Condition(
                    "qraux length inconsistent with the factorization".to_string(),
                )
                .into());
            }
        };
        let mut out: Vec<f64> = vec![f64::from_bits(r_core::object::NA_REAL_BITS); out_cols * ny];
        for col in 0..ny {
            let mut b: Vec<f64> = get_col(y, col).iter().map(|z| z.re).collect();
            // qty and coef share the forward Q' application exactly as
            // dqrsl arranges; qy applies Q in reverse reflector order.
            linpack_apply(&packed, m, &aux, k, &mut b, mode != "qy");
            if mode == "coef" {
                let mut coefb = b[..k.min(m)].to_vec();
                if linpack_backsolve(&packed, m, k.min(m), &mut coefb).is_err() {
                    return Err(
                        EvalError::Condition("exact singularity in 'qr.coef'".to_string()).into(),
                    );
                }
                for j in 0..k.min(out_cols) {
                    out[j + col * out_cols] = coefb[j];
                }
            } else {
                for i in 0..m {
                    out[i + col * out_cols] = b[i];
                }
            }
        }
        let out_id = heap.alloc(RObject::Real(out));
        return finish_qr_rhs(heap, interner, out_id, y, &mode, out_cols, ny, m);
    }

    // LAPACK / complex path over c64.
    let packed: Vec<c64> = match heap.object(packed_v) {
        Some(RObject::Complex(v)) => v.iter().map(|z| c(*z)).collect(),
        Some(RObject::Real(v)) => v.iter().map(|e| c64::new(*e, 0.0)).collect(),
        Some(RObject::Integer(v)) | Some(RObject::Logical(v)) => {
            v.iter().map(|e| c64::new(*e as f64, 0.0)).collect()
        }
        _ => return Err(matrix_arg_err()),
    };
    let aux: Vec<c64> = match heap.object(aux_v) {
        Some(RObject::Complex(v)) => v.iter().map(|z| c(*z)).collect(),
        Some(RObject::Real(v)) => v.iter().map(|e| c64::new(*e, 0.0)).collect(),
        Some(RObject::Integer(v)) => v.iter().map(|e| c64::new(*e as f64, 0.0)).collect(),
        _ => {
            return Err(EvalError::Condition(
                "qraux length inconsistent with the factorization".to_string(),
            )
            .into());
        }
    };
    let nan = c64::new(f64::from_bits(r_core::object::NA_REAL_BITS), 0.0);
    let mut out: Vec<c64> = vec![nan; out_cols * ny];
    for col in 0..ny {
        let b0: Vec<c64> = get_col(y, col);
        if mode == "coef" {
            let mut b = b0;
            lapack_apply(&packed, m, &aux, &mut b, true);
            let kuse = k.min(m).min(p);
            let mut coefb = b[..kuse].to_vec();
            if lapack_backsolve(&packed, m, kuse, &mut coefb).is_err() {
                return Err(
                    EvalError::Condition("exact singularity in 'qr.coef'".to_string()).into(),
                );
            }
            for j in 0..kuse.min(out_cols) {
                out[j + col * out_cols] = coefb[j];
            }
        } else {
            let mut b = b0;
            lapack_apply(&packed, m, &aux, &mut b, mode == "qty");
            for i in 0..m {
                out[i + col * out_cols] = b[i];
            }
        }
    }
    let out_id = if complex_out {
        heap.alloc(RObject::Complex(out.iter().map(|z| rc(*z)).collect()))
    } else {
        heap.alloc(RObject::Real(out.iter().map(|z| z.re).collect()))
    };
    finish_qr_rhs(heap, interner, out_id, y, &mode, out_cols, ny, m)
}

/// RHS shape restoration matching GNU's qy behavior — matrix
/// inputs keep dims and dimnames, vectors keep names.
#[allow(clippy::too_many_arguments)] // the qy restoration context exactly as GNU passes it
fn finish_qr_rhs(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    out_id: ValueId,
    y: ValueId,
    mode: &str,
    out_cols: usize,
    ny: usize,
    m: usize,
) -> EvalResult {
    let ydims = dims_of(heap, interner, y);
    if mode == "coef" {
        // coef output is always a fresh p×ny matrix; the wrapper arranges
        // pivot rows and names.
        return stamp_dim(heap, interner, out_id, out_cols, ny);
    }
    match ydims {
        Some(d) if d.len() == 2 => {
            let mut id = stamp_dim(heap, interner, out_id, m, ny)?;
            if let Some(dn) = get_attrib(heap, interner, y, "dimnames") {
                id = copy_with_attrib(heap, interner, id, "dimnames", dn).map_err(RSignal::from)?;
            }
            Ok(id)
        }
        _ => {
            let mut id = out_id;
            if let Some(nm) = get_attrib(heap, interner, y, "names") {
                id = copy_with_attrib(heap, interner, id, "names", nm).map_err(RSignal::from)?;
            }
            Ok(id)
        }
    }
}

// --- .svd(x, nu, nv) ---

pub fn svd_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 3)?;
    let x = force_if_promise(heap, interner, operands[0])?;
    let nu_v = force_if_promise(heap, interner, operands[1])?;
    let nv_v = force_if_promise(heap, interner, operands[2])?;
    let count = |v: ValueId| -> usize {
        match heap.object(v) {
            Some(RObject::Integer(vv)) if !vv.is_empty() => vv[0].max(0) as usize,
            Some(RObject::Real(vv)) if !vv.is_empty() => vv[0].max(0.0) as usize,
            _ => 0,
        }
    };
    let (m, p) = matrix_shape(heap, interner, x)?;
    if m == 0 || p == 0 {
        return Err(EvalError::Condition("a dimension is zero".to_string()).into());
    }
    // Column counts clamp to the decomposition's extents exactly as
    // upstream La.svd arranges — never allocating more columns than exist.
    let nu = count(nu_v).min(m);
    let nv = count(nv_v).min(p);
    // The full workspace plus results — square factor extents on both
    // sides — admitted before the decomposition commits.
    let workspace = m
        .checked_mul(m)
        .and_then(|mm| mm.checked_add(p.checked_mul(p)?))
        .unwrap_or(usize::MAX);
    admit_alloc(heap, workspace, 16)?;
    let is_complex = matches!(heap.object(x), Some(RObject::Complex(_)));
    let err = || -> RSignal { EvalError::Condition("svd decomposition failed".to_string()).into() };
    let minmp = m.min(p);
    let use_thin = nu <= minmp && nv <= minmp && (nu > 0 || nv > 0);

    // Real and complex lanes share the output assembly through c64-free
    // singular values plus per-lane U/V extraction.
    struct SvdOut {
        d: Vec<f64>,
        u: Option<Vec<c64>>,
        v: Option<Vec<c64>>,
    }

    let out = if is_complex {
        let data: Vec<c64> = match heap.object(x) {
            Some(RObject::Complex(v)) => v.iter().map(|z| c(*z)).collect(),
            _ => return Err(matrix_arg_err()),
        };
        if data.iter().any(|z| !z.re.is_finite() || !z.im.is_finite()) {
            return Err(
                EvalError::Condition("infinite or missing values in 'x'".to_string()).into(),
            );
        }
        let a = faer::Mat::<c64>::from_fn(m, p, |i, j| data[i + j * m]);
        if nu == 0 && nv == 0 {
            let d = a.singular_values().map_err(|_| err())?;
            SvdOut {
                d,
                u: None,
                v: None,
            }
        } else if use_thin {
            let sv = a.thin_svd().map_err(|_| err())?;
            let (u, v) = extract_uv_cmplx(&sv, m, p, nu, nv);
            let d: Vec<f64> = (0..minmp).map(|i| sv.S()[i].re).collect();
            SvdOut { d, u, v }
        } else {
            let sv = a.svd().map_err(|_| err())?;
            let (u, v) = extract_uv_cmplx(&sv, m, p, nu, nv);
            let d: Vec<f64> = (0..minmp).map(|i| sv.S()[i].re).collect();
            SvdOut { d, u, v }
        }
    } else {
        let data: Vec<f64> = match heap.object(x) {
            Some(RObject::Real(v)) => v.clone(),
            Some(RObject::Integer(v)) | Some(RObject::Logical(v)) => {
                v.iter().map(|e| *e as f64).collect()
            }
            _ => return Err(EvalError::Condition("matrix argument expected".to_string()).into()),
        };
        if data.iter().any(|v| !v.is_finite()) {
            return Err(
                EvalError::Condition("infinite or missing values in 'x'".to_string()).into(),
            );
        }
        let a = faer::Mat::<f64>::from_fn(m, p, |i, j| data[i + j * m]);
        if nu == 0 && nv == 0 {
            let d = a.singular_values().map_err(|_| err())?;
            SvdOut {
                d,
                u: None,
                v: None,
            }
        } else if use_thin {
            let sv = a.thin_svd().map_err(|_| err())?;
            let (u, v) = extract_uv_real(&sv, m, p, nu, nv);
            let d: Vec<f64> = (0..minmp).map(|i| sv.S()[i]).collect();
            SvdOut { d, u, v }
        } else {
            let sv = a.svd().map_err(|_| err())?;
            let (u, v) = extract_uv_real(&sv, m, p, nu, nv);
            let d: Vec<f64> = (0..minmp).map(|i| sv.S()[i]).collect();
            SvdOut { d, u, v }
        }
    };

    let mut entries: Vec<(&str, ValueId)> = Vec::new();
    let d_id = heap.alloc(RObject::Real(out.d));
    entries.push(("d", d_id));
    if let Some(uvec) = out.u {
        let uid = if is_complex {
            heap.alloc(RObject::Complex(uvec.iter().map(|z| rc(*z)).collect()))
        } else {
            heap.alloc(RObject::Real(uvec.iter().map(|z| z.re).collect()))
        };
        let uid = stamp_dim(heap, interner, uid, m, nu)?;
        entries.push(("u", uid));
    }
    if let Some(vvec) = out.v {
        let vid = if is_complex {
            heap.alloc(RObject::Complex(vvec.iter().map(|z| rc(*z)).collect()))
        } else {
            heap.alloc(RObject::Real(vvec.iter().map(|z| z.re).collect()))
        };
        let vid = stamp_dim(heap, interner, vid, p, nv)?;
        entries.push(("v", vid));
    }
    named_list(heap, interner, entries)
}

fn extract_uv_real(
    sv: &faer::linalg::solvers::Svd<f64>,
    m: usize,
    p: usize,
    nu: usize,
    nv: usize,
) -> (Option<Vec<c64>>, Option<Vec<c64>>) {
    let u = if nu > 0 {
        let uref = sv.U();
        let cols = uref.ncols().min(nu);
        let mut out = vec![c64::new(0.0, 0.0); m * nu];
        for j in 0..cols {
            for i in 0..m {
                out[i + j * m] = c64::new(uref[(i, j)], 0.0);
            }
        }
        Some(out)
    } else {
        None
    };
    let v = if nv > 0 {
        let vref = sv.V();
        let cols = vref.ncols().min(nv);
        let mut out = vec![c64::new(0.0, 0.0); p * nv];
        for j in 0..cols {
            for i in 0..p {
                out[i + j * p] = c64::new(vref[(i, j)], 0.0);
            }
        }
        Some(out)
    } else {
        None
    };
    let _ = m;
    (u, v)
}

fn extract_uv_cmplx(
    sv: &faer::linalg::solvers::Svd<c64>,
    m: usize,
    p: usize,
    nu: usize,
    nv: usize,
) -> (Option<Vec<c64>>, Option<Vec<c64>>) {
    let u = if nu > 0 {
        let uref = sv.U();
        let cols = uref.ncols().min(nu);
        let mut out = vec![c64::new(0.0, 0.0); m * nu];
        for j in 0..cols {
            for i in 0..m {
                out[i + j * m] = uref[(i, j)];
            }
        }
        Some(out)
    } else {
        None
    };
    let v = if nv > 0 {
        let vref = sv.V();
        let cols = vref.ncols().min(nv);
        let mut out = vec![c64::new(0.0, 0.0); p * nv];
        for j in 0..cols {
            for i in 0..p {
                out[i + j * p] = vref[(i, j)];
            }
        }
        Some(out)
    } else {
        None
    };
    (u, v)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// dqrdc2 rank detection exactly as LINPACK arranges — rank-deficient
    /// columns pivot right and Q'x triangularizes, the LAPACK path
    /// reconstructing X through pivot inversion.
    #[test]
    fn qr_kernels_reconstruct_and_rank() {
        // Rank-deficient wide matrix: column 3 = column 1 + column 2.
        let x = [
            1.0, 2.0, 3.0, // col 1
            4.0, 5.0, 6.0, // col 2
            5.0, 7.0, 9.0, // col 3 = col1+col2
        ];
        let (n, p) = (3usize, 3usize);
        let mut data = x.to_vec();
        let mut qraux = vec![0.0; p];
        let mut jpvt: Vec<i32> = (1..=p as i32).collect();
        let mut work = vec![0.0; 2 * p];
        let mut rank = 0i32;
        dqrdc2_impl(
            &mut data, n, n, p, 1e-7, &mut rank, &mut qraux, &mut jpvt, &mut work,
        );
        assert_eq!(rank, 2);
        // Reconstruct: Q*R approximates X[, pivot] through the reflector
        // application helper.
        let mut e = vec![0.0; n];
        for col in 0..2 {
            // R column
            let rcol: Vec<f64> = (0..n)
                .map(|i| if i <= col { data[i + col * n] } else { 0.0 })
                .collect();
            // Apply Q to R column: Qr = Q * rcol — reverse reflector order.
            let mut b = rcol.clone();
            linpack_apply(&data, n, &qraux, rank as usize, &mut b, false);
            e[..n].copy_from_slice(&b[..n]);
            let orig_col = jpvt[col] as usize - 1;
            for i in 0..n {
                let expect = x[i + orig_col * n];
                assert!(
                    (e[i] - expect).abs() < 1e-9,
                    "col {col} row {i}: {} vs {expect}",
                    e[i]
                );
            }
        }
        // Complex GEQP3: rotation-like matrix reconstructs exactly.
        let m = 2usize;
        let pp = 2usize;
        let mut a = vec![
            c64::new(1.0, 1.0),
            c64::new(3.0, 2.0), // col 1 (rows)
            c64::new(2.0, 1.0),
            c64::new(4.0, 2.0), // col 2
        ];
        let orig = a.clone();
        let (taus, pivot) = geqp3(&mut a, m, pp);
        assert_eq!(taus.len(), 2);
        // Apply Q to Q^H x = x reconstruction: take R upper, build X
        // column by column: X[:, pivot[j]] = Q * R[:, j].
        for j in 0..pp {
            let mut rcol = vec![c64::new(0.0, 0.0); m];
            for i in 0..=j.min(m - 1) {
                rcol[i] = a[i + j * m];
            }
            lapack_apply(&a, m, &taus, &mut rcol, false);
            let oc = pivot[j] as usize - 1;
            for i in 0..m {
                let expect = orig[i + oc * m];
                assert!((rcol[i] - expect).norm() < 1e-9, "cmplx col {j} row {i}");
            }
        }
    }
}
