//! GNU stats' exact null distributions for the classical rank and
//! Kolmogorov-Smirnov tests: kendall.c (`pKendall`), prho.c (`pRho`),
//! ansari.c (`pAnsari`, `qAnsari`) and ks.c (`pkolmogorov_two_exact`,
//! `pkolmogorov_two_limit`, `psmirnov_exact`, `Smirnov_sim`), transcribed
//! routine for routine so the htest R code reaches the same numbers.

mod swilk;
pub(super) use swilk::swilk;

use super::*;
use r_core::object::NA_INTEGER;

fn real_vector(heap: &Heap, value: ValueId) -> Result<Vec<f64>, RSignal> {
    reals_of_value(heap, value).map_err(RSignal::from)
}

fn scalar_int(heap: &Heap, value: ValueId) -> i32 {
    super::coercion::first_as_integer(heap, value)
}

fn arity(values: &[ValueId], expected: usize, symbol: &str) -> Result<(), RSignal> {
    if values.len() == expected {
        Ok(())
    } else {
        Err(EvalError::Condition(format!(
            "Incorrect number of arguments ({}), expecting {expected} for '{symbol}'",
            values.len()
        ))
        .into())
    }
}

// ---- kendall.c ----------------------------------------------------------

fn ckendall(k: i64, n: usize, w: &mut [Vec<f64>]) -> f64 {
    let u = (n * n.saturating_sub(1) / 2) as i64;
    if k < 0 || k > u {
        return 0.0;
    }
    if w[n].is_empty() {
        w[n] = vec![-1.0; u as usize + 1];
    }
    if w[n][k as usize] < 0.0 {
        w[n][k as usize] = if n == 1 {
            f64::from(u8::from(k == 0))
        } else {
            (0..n as i64).map(|i| ckendall(k - i, n - 1, w)).sum()
        };
    }
    w[n][k as usize]
}

pub(super) fn p_kendall(heap: &mut Heap, values: &[ValueId]) -> EvalResult {
    arity(values, 2, "pKendall")?;
    let q = real_vector(heap, values[0])?;
    let n = scalar_int(heap, values[1]).max(0) as usize;
    let mut w: Vec<Vec<f64>> = vec![Vec::new(); n + 1];
    let max = (n * n.saturating_sub(1) / 2) as f64;
    let nfact = r_math::special::gamma::gammafn((n + 1) as f64);
    let out = q
        .iter()
        .map(|&qi| {
            let q = (qi + 1e-7).floor();
            if q < 0.0 {
                0.0
            } else if q > max {
                1.0
            } else {
                let mut p = 0.0;
                for j in 0..=(q as i64) {
                    p += ckendall(j, n, &mut w);
                }
                p / nfact
            }
        })
        .collect();
    Ok(heap.alloc(RObject::Real(out)))
}

// ---- prho.c -------------------------------------------------------------

fn prho(n: i32, is: f64, lower_tail: bool) -> Option<f64> {
    const C: [f64; 12] = [
        0.2274, 0.2531, 0.1745, 0.0758, 0.1033, 0.3932, 0.0879, 0.0151, 0.0072, 0.0831, 0.0131,
        4.6e-4,
    ];
    const N_SMALL: i32 = 9;
    let mut pv = if lower_tail { 0.0 } else { 1.0 };
    if n <= 1 {
        return None;
    }
    if is <= 0.0 {
        return Some(pv);
    }
    let mut n3 = f64::from(n);
    n3 *= (n3 * n3 - 1.0) / 3.0;
    if is > n3 {
        return Some(1.0 - pv);
    }
    if n <= N_SMALL {
        let n_us = n as usize;
        let mut l: Vec<i32> = (1..=n).collect();
        let nfac: i64 = (1..=i64::from(n)).product();
        let mut ifr: i64 = 0;
        if is == n3 {
            ifr = 1;
        } else {
            for _ in 0..nfac {
                let mut ise = 0i64;
                for (i, &li) in l.iter().enumerate() {
                    let n1 = i64::from(i as i32 + 1 - li);
                    ise += n1 * n1;
                }
                if is <= ise as f64 {
                    ifr += 1;
                }
                let mut n1 = n_us;
                loop {
                    let mt = l[0];
                    for i in 1..n1 {
                        l[i - 1] = l[i];
                    }
                    n1 -= 1;
                    l[n1] = mt;
                    if !(mt as usize == n1 + 1 && n1 > 1) {
                        break;
                    }
                }
            }
        }
        let num = if lower_tail { nfac - ifr } else { ifr };
        pv = num as f64 / nfac as f64;
    } else {
        let mut y = f64::from(n);
        let b = 1.0 / y;
        let x = (6.0 * (is - 1.0) * b / (y * y - 1.0) - 1.0) * (y - 1.0).sqrt();
        y = x * x;
        let u = x
            * b
            * (C[0]
                + b * (C[1] + C[2] * b)
                + y * (-C[3] + b * (C[4] + C[5] * b)
                    - y * b
                        * (C[6] + C[7] * b - y * (C[8] - C[9] * b + y * b * (C[10] - C[11] * y)))));
        y = u / (y / 2.0).exp();
        pv = (if lower_tail { -y } else { y })
            + r_math::dist::normal::pnorm(x, 0.0, 1.0, i32::from(lower_tail), 0);
        pv = pv.clamp(0.0, 1.0);
    }
    Some(pv)
}

pub(super) fn p_rho(heap: &mut Heap, values: &[ValueId]) -> EvalResult {
    arity(values, 3, "pRho")?;
    let s = first_real(heap, values[0]).unwrap_or(f64::NAN);
    let n = scalar_int(heap, values[1]);
    let lower = scalar_int(heap, values[2]);
    match prho(n, s, lower != 0) {
        Some(p) => Ok(heap.alloc(RObject::Real(vec![p]))),
        None => Err(EvalError::Condition(
            "invalid sample size 'n' in C routine prho(n,s,*)".to_string(),
        )
        .into()),
    }
}

// ---- ansari.c -----------------------------------------------------------

// Keep a single row of GNU's recurrence. At each n, row i holds counts
// indexed from l(i), so the old row i already accounts for (i, n-1).
// Add row i-1 from the current n, shifted by the newly included rank.
fn ansari_distribution(
    heap: &Heap,
    m: usize,
    n: usize,
    queries: usize,
) -> Result<Vec<f64>, RSignal> {
    let too_large = || EvalError::TypeError("Ansari workspace is too large");
    let product = m.checked_mul(n).ok_or_else(too_large)?;
    if product == 0 {
        heap.check_allocation(
            queries.checked_add(1).ok_or_else(too_large)?,
            size_of::<f64>(),
        )?;
        return Ok(vec![1.0]);
    }
    // Exchanging the two samples complements the rank sum. Store rows
    // for the smaller sample, then reverse the final histogram if needed.
    let reverse = m > n;
    let (m, n) = (m.min(n), m.max(n));
    // The number of additions is at most mn + m(m-1)n(n+1)/8.
    // A small workspace alone cannot bound the cost for skewed samples.
    let updates = product as u128 + product as u128 * (m - 1) as u128 * (n + 1) as u128 / 8;
    if updates > 1 << 28 {
        return Err(EvalError::TypeError("exact Ansari calculation is too large").into());
    }
    let width = product / 2 + 1;
    let cells = width.checked_mul(m + 1).ok_or_else(too_large)?;
    heap.check_allocation(
        cells.checked_add(queries).ok_or_else(too_large)?,
        size_of::<f64>(),
    )?;
    if cells > (256 << 20) / size_of::<f64>() {
        return Err(too_large().into());
    }
    let mut w = Vec::new();
    w.try_reserve_exact(cells).map_err(|_| too_large())?;
    w.resize(cells, 0.0);
    for row in w.chunks_exact_mut(width) {
        row[0] = 1.0;
    }
    for j in 1..=n {
        heap.check_numerical_limits()?;
        for i in 1..=m {
            let shift = (i + j).div_ceil(2) - i.div_ceil(2);
            let (before, rest) = w.split_at_mut(i * width);
            let source = &before[(i - 1) * width..][..=(i - 1) * j / 2];
            let target = &mut rest[shift..][..source.len()];
            for (dst, src) in target.chunks_mut(16384).zip(source.chunks(16384)) {
                heap.check_numerical_limits()?;
                for (value, count) in dst.iter_mut().zip(src) {
                    *value += *count;
                }
            }
        }
    }
    w.copy_within(m * width.., 0);
    w.truncate(width);
    if reverse {
        w.reverse();
    }
    Ok(w)
}

fn ansari(heap: &mut Heap, values: &[ValueId], quantile: bool) -> EvalResult {
    arity(values, 3, if quantile { "qAnsari" } else { "pAnsari" })?;
    let size = |id| {
        usize::try_from(scalar_int(heap, id))
            .map_err(|_| EvalError::TypeError("invalid sample size"))
    };
    let m = size(values[1])?;
    let n = size(values[2])?;
    let l = (m as u64 + 1).pow(2) / 4;
    let u = l + (m as u64 * n as u64) / 2;
    if u > i32::MAX as u64 {
        return Err(EvalError::TypeError("Ansari statistic is too large").into());
    }
    let count = r_core::prim::vector_length(heap, values[0]).unwrap_or(0);
    heap.check_allocation(count, size_of::<f64>())?;
    let mut out = real_vector(heap, values[0])?;
    if out.is_empty() {
        return Ok(heap.alloc(RObject::Real(out)));
    }
    if quantile && out.iter().any(|p| !(0.0..=1.0).contains(p)) {
        return Err(
            EvalError::Condition("probabilities outside [0,1] in qansari()".to_string()).into(),
        );
    }
    let c = r_math::special::choose::choose((m + n) as f64, m as f64);
    if !c.is_finite() {
        return Err(EvalError::TypeError("Ansari sample sizes are too large").into());
    }
    let mut counts = ansari_distribution(heap, m, n, out.len())?;
    // GNU divides each term for quantiles but divides the final sum for CDFs.
    let mut total = 0.0;
    for chunk in counts.chunks_mut(16384) {
        heap.check_numerical_limits()?;
        for x in chunk {
            total += if quantile { *x / c } else { *x };
            *x = total;
        }
    }
    for chunk in out.chunks_mut(16384) {
        heap.check_numerical_limits()?;
        for x in chunk {
            *x = if quantile {
                if *x == 1.0 {
                    u as f64
                } else {
                    let rank = counts.partition_point(|p| *p < *x).min(counts.len() - 1);
                    (l + rank as u64) as f64
                }
            } else {
                let q = (*x + 1e-7).floor();
                if q.is_nan() || q < l as f64 {
                    0.0
                } else if q > u as f64 {
                    1.0
                } else {
                    counts[q as usize - l as usize] / c
                }
            };
        }
    }
    Ok(heap.alloc(RObject::Real(out)))
}

pub(super) fn p_ansari(heap: &mut Heap, values: &[ValueId]) -> EvalResult {
    ansari(heap, values, false)
}
pub(super) fn q_ansari(heap: &mut Heap, values: &[ValueId]) -> EvalResult {
    ansari(heap, values, true)
}

// ---- ks.c ---------------------------------------------------------------

fn k2l(x: f64, lower: bool, tol: f64) -> f64 {
    if x <= 0.0 {
        return if lower { 0.0 } else { 1.0 };
    }
    if x < 1.0 {
        let k_max = (2.0 - tol.ln()).sqrt() as i32;
        let w = x.ln();
        let z = -(std::f64::consts::FRAC_PI_2 * std::f64::consts::FRAC_PI_4) / (x * x);
        let mut s = 0.0;
        let mut k = 1;
        while k < k_max {
            s += (f64::from(k * k) * z - w).exp();
            k += 2;
        }
        let p = s / (1.0 / (2.0 * std::f64::consts::PI).sqrt());
        if lower { p } else { 1.0 - p }
    } else {
        let z = -2.0 * x * x;
        let mut s = -1.0;
        let (mut k, mut old, mut new) = if lower {
            (1i32, 0.0, 1.0)
        } else {
            (2i32, 0.0, 2.0 * z.exp())
        };
        while (old - new).abs() > tol {
            old = new;
            new += 2.0 * s * (z * f64::from(k) * f64::from(k)).exp();
            s *= -1.0;
            k += 1;
        }
        new
    }
}

pub(super) fn pkolmogorov_two_limit(heap: &mut Heap, values: &[ValueId]) -> EvalResult {
    arity(values, 3, "pkolmogorov_two_limit")?;
    let q = real_vector(heap, values[0])?;
    let lower = scalar_int(heap, values[1]) != 0;
    let tol = first_real(heap, values[2]).unwrap_or(f64::NAN);
    let out = q.iter().map(|&x| k2l(x, lower, tol)).collect();
    Ok(heap.alloc(RObject::Real(out)))
}

fn smirnov_test(two: bool, q: f64, r: f64, s: f64) -> bool {
    if two {
        (r - s).abs() >= q
    } else {
        (r - s) >= q
    }
}

fn psmirnov_lower(q: f64, m: usize, n: usize, z: Option<&[i32]>, two: bool) -> f64 {
    let (md, nd) = (m as f64, n as f64);
    let tie = |idx: usize| z.is_none_or(|z| z[idx] != 0);
    let mut u = vec![0.0; n + 1];
    u[0] = 1.0;
    for j in 1..=n {
        u[j] = if smirnov_test(two, q, 0.0, j as f64 / nd) && tie(j) {
            0.0
        } else {
            u[j - 1]
        };
    }
    for i in 1..=m {
        let w = i as f64 / (i + n) as f64;
        u[0] = if smirnov_test(two, q, i as f64 / md, 0.0) && tie(i) {
            0.0
        } else {
            w * u[0]
        };
        for j in 1..=n {
            u[j] = if smirnov_test(two, q, i as f64 / md, j as f64 / nd) && tie(i + j) {
                0.0
            } else {
                w * u[j] + u[j - 1]
            };
        }
    }
    u[n]
}

fn psmirnov_upper(q: f64, m: usize, n: usize, z: Option<&[i32]>, two: bool) -> f64 {
    let (md, nd) = (m as f64, n as f64);
    let tie = |idx: usize| z.is_none_or(|z| z[idx] != 0);
    let mut u = vec![0.0; n + 1];
    for j in 1..=n {
        u[j] = if smirnov_test(two, q, 0.0, j as f64 / nd) && tie(j) {
            1.0
        } else {
            u[j - 1]
        };
    }
    for i in 1..=m {
        if smirnov_test(two, q, i as f64 / md, 0.0) && tie(i) {
            u[0] = 1.0;
        }
        for j in 1..=n {
            if smirnov_test(two, q, i as f64 / md, j as f64 / nd) && tie(i + j) {
                u[j] = 1.0;
            } else {
                let v = i as f64 / (i + j) as f64;
                let w = j as f64 / (i + j) as f64;
                u[j] = v * u[j] + w * u[j - 1];
            }
        }
    }
    u[n]
}

pub(super) fn psmirnov_exact(heap: &mut Heap, values: &[ValueId]) -> EvalResult {
    arity(values, 6, "psmirnov_exact")?;
    let qs = real_vector(heap, values[0])?;
    let m = scalar_int(heap, values[1]).max(0) as usize;
    let n = scalar_int(heap, values[2]).max(0) as usize;
    let z: Option<Vec<i32>> = match heap.object(values[3]) {
        Some(RObject::Nil) | None => None,
        Some(RObject::Integer(v) | RObject::Logical(v)) => Some(v.clone()),
        Some(RObject::Real(v)) => Some(
            v.iter()
                .map(|x| if x.is_nan() { NA_INTEGER } else { *x as i32 })
                .collect(),
        ),
        _ => return Err(EvalError::Condition("invalid 'z' argument".to_string()).into()),
    };
    if let Some(z) = &z
        && z.len() < m + n + 1
    {
        return Err(EvalError::Condition("invalid 'z' argument".to_string()).into());
    }
    let two = scalar_int(heap, values[4]) != 0;
    let lower = scalar_int(heap, values[5]) != 0;
    let (md, nd) = (m as f64, n as f64);
    let out = qs
        .iter()
        .map(|&q| {
            let q = (0.5 + (q * md * nd - 1e-7).floor()) / (md * nd);
            if lower {
                psmirnov_lower(q, m, n, z.as_deref(), two)
            } else {
                psmirnov_upper(q, m, n, z.as_deref(), two)
            }
        })
        .collect();
    Ok(heap.alloc(RObject::Real(out)))
}

fn m_multiply(a: &[f64], b: &[f64], c: &mut [f64], m: usize) {
    for i in 0..m {
        for j in 0..m {
            let mut s = 0.0;
            for k in 0..m {
                s += a[i * m + k] * b[k * m + j];
            }
            c[i * m + j] = s;
        }
    }
}

fn m_power(a: &[f64], ea: i32, v: &mut [f64], ev: &mut i32, m: usize, n: i32) {
    if n == 1 {
        v.copy_from_slice(a);
        *ev = ea;
        return;
    }
    m_power(a, ea, v, ev, m, n / 2);
    let mut b = vec![0.0; m * m];
    m_multiply(v, v, &mut b, m);
    let eb = 2 * *ev;
    if n % 2 == 0 {
        v.copy_from_slice(&b);
        *ev = eb;
    } else {
        m_multiply(a, &b, v, m);
        *ev = ea + eb;
    }
    if v[(m / 2) * m + (m / 2)] > 1e140 {
        for x in v.iter_mut() {
            *x *= 1e-140;
        }
        *ev += 140;
    }
}

fn k2x(n: i32, d: f64) -> f64 {
    let nd = f64::from(n);
    let k = (nd * d) as i32 + 1;
    let m = (2 * k - 1) as usize;
    let h = f64::from(k) - nd * d;
    let mut hm = vec![0.0; m * m];
    for i in 0..m {
        for j in 0..m {
            hm[i * m + j] = if (i as i64) - (j as i64) + 1 < 0 {
                0.0
            } else {
                1.0
            };
        }
    }
    for i in 0..m {
        hm[i * m] -= h.powi(i as i32 + 1);
        hm[(m - 1) * m + i] -= h.powi((m - i) as i32);
    }
    hm[(m - 1) * m] += if 2.0 * h - 1.0 > 0.0 {
        (2.0 * h - 1.0).powi(m as i32)
    } else {
        0.0
    };
    for i in 0..m {
        for j in 0..m {
            if (i as i64) - (j as i64) + 1 > 0 {
                for g in 1..=(i - j + 1) {
                    hm[i * m + j] /= g as f64;
                }
            }
        }
    }
    let mut q = vec![0.0; m * m];
    let mut eq = 0;
    m_power(&hm, 0, &mut q, &mut eq, m, n);
    let ku = (k - 1) as usize;
    let mut s = q[ku * m + ku];
    for i in 1..=n {
        s = s * f64::from(i) / nd;
        if s < 1e-140 {
            s *= 1e140;
            eq -= 140;
        }
    }
    s * 10f64.powi(eq)
}

pub(super) fn pkolmogorov_two_exact(heap: &mut Heap, values: &[ValueId]) -> EvalResult {
    arity(values, 2, "pkolmogorov_two_exact")?;
    let q = real_vector(heap, values[0])?;
    let n = scalar_int(heap, values[1]);
    let out = q.iter().map(|&d| k2x(n, d)).collect();
    Ok(heap.alloc(RObject::Real(out)))
}

pub(super) fn smirnov_sim(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
    caller_env: ValueId,
) -> EvalResult {
    arity(values, 4, "Smirnov_sim")?;
    let to_ints = |heap: &Heap, v: ValueId| -> Vec<i32> {
        match heap.object(v) {
            Some(RObject::Integer(x) | RObject::Logical(x)) => x.clone(),
            _ => reals_of_value(heap, v)
                .unwrap_or_default()
                .iter()
                .map(|x| if x.is_nan() { NA_INTEGER } else { *x as i32 })
                .collect(),
        }
    };
    let sr = to_ints(heap, values[0]);
    let sc = to_ints(heap, values[1]);
    let b = scalar_int(heap, values[2]).max(0) as usize;
    let twosided = scalar_int(heap, values[3]) != 0;
    if sc.len() != 2 {
        return Err(EvalError::Condition(
            "Smirnov statistic only defined for two groups".to_string(),
        )
        .into());
    }
    let mut n: i32 = 0;
    for &r in &sr {
        n = n
            .checked_add(r)
            .ok_or_else(|| EvalError::Condition("Sample size too large".to_string()))?;
    }
    let nrow = sr.len();
    let total = n.max(0) as usize;
    let mut fact = vec![0.0; total + 1];
    for i in 2..=total {
        fact[i] = fact[i - 1] + (i as f64).ln();
    }
    let mut observed = vec![0i32; nrow * 2];
    let mut jwork = vec![0i32; 2];
    let mut results = Vec::with_capacity(b);
    r_stats::import_random_seed(heap, interner, caller_env)?;
    {
        let mut uniforms = || heap.rng.unif();
        for _ in 0..b {
            r_stats::rcont2(
                &mut uniforms,
                nrow,
                2,
                &sr,
                &sc,
                n,
                &fact,
                &mut jwork,
                &mut observed,
            );
            let (mut s, mut cs0, mut cs1) = (0.0f64, 0i32, 0i32);
            for j in 0..nrow {
                cs0 += observed[j];
                cs1 += observed[nrow + j];
                let mut diff =
                    f64::from(cs0) / f64::from(sc[0]) - f64::from(cs1) / f64::from(sc[1]);
                if twosided {
                    diff = diff.abs();
                }
                if diff > s {
                    s = diff;
                }
            }
            results.push(s);
        }
    }
    r_stats::sync_random_seed(heap, interner, caller_env);
    Ok(heap.alloc(RObject::Real(results)))
}

// ---- d2x2xk.c -----------------------------------------------------------

/// Exact conditional distribution of the sum of the (1,1) cells of K 2x2
/// tables with fixed margins (mantelhaen.test(exact = TRUE)).
pub(super) fn d2x2xk(heap: &mut Heap, values: &[ValueId]) -> EvalResult {
    arity(values, 5, "d2x2xk")?;
    let k = scalar_int(heap, values[0]).max(0) as usize;
    let m = real_vector(heap, values[1])?;
    let n = real_vector(heap, values[2])?;
    let t = real_vector(heap, values[3])?;
    let rn = scalar_int(heap, values[4]).max(0) as usize;
    if m.len() < k || n.len() < k || t.len() < k {
        return Err(EvalError::Condition("invalid table margins".to_string()).into());
    }
    let mut c: Vec<f64> = vec![1.0];
    let mut l = 0usize;
    for i in 0..k {
        let y = 0.max((t[i] - n[i]) as i64);
        let z = (m[i] as i64).min(t[i] as i64);
        let width = (z - y).max(-1);
        let mut next = vec![0.0; (l as i64 + width + 1).max(0) as usize];
        for j in 0..=width {
            let u = r_math::dist::hypergeometric::dhyper((j + y) as f64, m[i], n[i], t[i], 0);
            for w in 0..=l {
                next[w + j as usize] += c[w] * u;
            }
        }
        l = (l as i64 + width).max(0) as usize;
        c = next;
    }
    let total: f64 = c.iter().take(l + 1).sum();
    let mut out = vec![0.0; rn];
    for (j, slot) in out.iter_mut().enumerate().take(l + 1) {
        *slot = c.get(j).copied().unwrap_or(0.0) / total;
    }
    Ok(heap.alloc(RObject::Real(out)))
}
