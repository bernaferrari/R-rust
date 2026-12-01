//! GNU's ansari.c exactly: the exact distribution of the Ansari-Bradley
//! test statistic through the memoized cansari recursion.

use std::collections::HashMap;

fn cansari(k: i64, m: i64, n: i64, memo: &mut HashMap<(i64, i64, i64), f64>) -> f64 {
    let l = ((m + 1) * (m + 1)) / 4;
    let u = l + (m * n) / 2;
    if k < l || k > u {
        return 0.0;
    }
    if let Some(&v) = memo.get(&(k, m, n)) {
        return v;
    }
    let v = if m == 0 {
        if k == 0 { 1.0 } else { 0.0 }
    } else if n == 0 {
        if k == l { 1.0 } else { 0.0 }
    } else {
        cansari(k, m, n - 1, memo) + cansari(k - (m + n + 1) / 2, m - 1, n, memo)
    };
    memo.insert((k, m, n), v);
    v
}

fn choose(n: f64, k: f64) -> f64 {
    // binomial coefficient exactly as Rmath's choose for integral args
    let n = n.round();
    let k = k.round();
    if k < 0.0 || k > n {
        return 0.0;
    }
    let k = k.min(n - k);
    let mut r = 1.0f64;
    for i in 0..(k as i64) {
        r = r * (n - i as f64) / (i as f64 + 1.0);
    }
    r
}

/// pansari(q, m, n): cumulative probability for a single q, exactly GNU's
/// loop arrangement: floor(q + 1e-7) clamped to the [l, u] lattice.
pub fn pansari(q: f64, m: i64, n: i64) -> f64 {
    let l = ((m + 1) * (m + 1)) / 4;
    let u = l + (m * n) / 2;
    let c = choose((m + n) as f64, m as f64);
    let qq = (q + 1e-7).floor() as i64;
    if qq < l {
        0.0
    } else if qq > u {
        1.0
    } else {
        let mut memo = HashMap::new();
        let mut p = 0.0;
        for j in l..=qq {
            p += cansari(j, m, n, &mut memo);
        }
        p / c
    }
}
