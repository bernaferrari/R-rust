//! GNU's stl seasonal-trend decomposition transliterated statement-for-
//! statement from src/library/stats/src/stl.c — the exact loop order and
//! weight discipline of the loess core preserved throughout, including the
//! historical partial-sort selection behavior used by the robust weights.

// The transliteration keeps the C loop shapes deliberately: index loops
// mirror the original for-loops including their boundary arithmetic, and
// the counter variables read exactly as the reference arranges them.
#![allow(
    clippy::needless_range_loop,
    clippy::explicit_counter_loop,
    clippy::int_plus_one,
    clippy::too_many_arguments
)]

fn pow3(x: f64) -> f64 {
    let x3 = x * x * x;
    let inner = 1.0 - x3;
    inner * inner * inner
}

/// stlest — the single-point loess estimate with tricube weights.
/// Returns None exactly as the C's `ok = false` arranges.
#[allow(clippy::too_many_arguments)]
fn stlest(
    y: &[f64],
    n: usize,
    len: usize,
    ideg: i32,
    xs: f64,
    nleft: usize,
    nright: usize,
    w: &mut [f64],
    use_rw: bool,
    rw: &[f64],
) -> Option<f64> {
    let range = (n - 1) as f64;
    let mut h = (xs - nleft as f64).max(nright as f64 - xs);
    if len > n {
        h += ((len - n) / 2) as f64;
    }
    let h9 = h * 0.999;
    let h1 = h * 0.001;
    let mut a = 0.0;
    for j in (nleft - 1)..nright {
        let r = ((j + 1) as f64 - xs).abs();
        if r <= h9 {
            if r <= h1 {
                w[j] = 1.0;
            } else {
                w[j] = pow3(r / h);
            }
            if use_rw {
                w[j] *= rw[j];
            }
            a += w[j];
        } else {
            w[j] = 0.0;
        }
    }
    if a <= 0.0 {
        return None;
    }
    for j in (nleft - 1)..nright {
        w[j] /= a;
    }
    if h > 0.0 && ideg > 0 {
        let mut am = 0.0;
        for j in (nleft - 1)..nright {
            am = w[j].mul_add((j + 1) as f64, am);
        }
        let mut b = xs - am;
        let mut c = 0.0;
        for j in (nleft - 1)..nright {
            let d = (j + 1) as f64 - am;
            c = w[j].mul_add(d * d, c);
        }
        if c.sqrt() > range * 0.001 {
            b /= c;
            for j in (nleft - 1)..nright {
                w[j] *= b.mul_add((j + 1) as f64 - am, 1.0);
            }
        }
    }
    let mut ys = 0.0;
    for j in (nleft - 1)..nright {
        ys = w[j].mul_add(y[j], ys);
    }
    Some(ys)
}

/// stless — the loess smoothing with the jump-interpolation arrangement.
fn stless(
    y: &[f64],
    n: usize,
    len: usize,
    ideg: i32,
    njump: usize,
    use_rw: bool,
    rw: &[f64],
    ys: &mut [f64],
    res: &mut [f64],
) {
    if n < 2 {
        ys[0] = y[0];
        return;
    }
    let newnj = njump.min(n - 1);
    let mut nleft = 1usize;
    let mut nright = len;
    if len >= n {
        nleft = 1;
        nright = n;
        let mut i = 0;
        while i < n {
            match stlest(
                y,
                n,
                len,
                ideg,
                (i + 1) as f64,
                nleft,
                nright,
                res,
                use_rw,
                rw,
            ) {
                Some(v) => ys[i] = v,
                None => ys[i] = y[i],
            }
            i += newnj;
        }
    } else {
        let nsh = len.div_ceil(2);
        if newnj == 1 {
            nleft = 1;
            nright = len;
            for i in 0..n {
                if i + 1 > nsh && nright != n {
                    nleft += 1;
                    nright += 1;
                }
                match stlest(
                    y,
                    n,
                    len,
                    ideg,
                    (i + 1) as f64,
                    nleft,
                    nright,
                    res,
                    use_rw,
                    rw,
                ) {
                    Some(v) => ys[i] = v,
                    None => ys[i] = y[i],
                }
            }
        } else {
            let mut i = 0;
            while i < n {
                if i + 1 < nsh {
                    nleft = 1;
                    nright = len;
                } else if i >= n - nsh {
                    nleft = n - len + 1;
                    nright = n;
                } else {
                    nleft = i + 1 - nsh + 1;
                    nright = len + i + 1 - nsh;
                }
                match stlest(
                    y,
                    n,
                    len,
                    ideg,
                    (i + 1) as f64,
                    nleft,
                    nright,
                    res,
                    use_rw,
                    rw,
                ) {
                    Some(v) => ys[i] = v,
                    None => ys[i] = y[i],
                }
                i += newnj;
            }
        }
    }
    if newnj != 1 {
        let mut i = 0;
        while i + newnj <= n - newnj + newnj - 1 && i < n.saturating_sub(newnj) {
            // C: for (int i = 0; i < n-newnj; i += newnj)
            if i >= n.saturating_sub(newnj) {
                break;
            }
            let delta = (ys[i + newnj] - ys[i]) / newnj as f64;
            let mut j = i + 1;
            while j <= i + newnj - 1 {
                ys[j] = delta.mul_add((j - i) as f64, ys[i]);
                j += 1;
            }
            i += newnj;
        }
        let k = (n - 1) / newnj * newnj;
        if k != n - 1 {
            let last = match stlest(y, n, len, ideg, n as f64, nleft, nright, res, use_rw, rw) {
                Some(v) => v,
                None => y[n - 1],
            };
            ys[n - 1] = last;
            if k != n - 1 {
                let delta = (ys[n - 1] - ys[k]) / (n - 1 - k) as f64;
                let mut j = k + 1;
                while j < n - 1 {
                    ys[j] = delta.mul_add((j - k) as f64, ys[k]);
                    j += 1;
                }
            }
        }
    }
}

/// stlma — the running mean exactly as the sliding-sum arrangement.
fn stlma(x: &[f64], n: usize, len: usize, ave: &mut [f64]) {
    let flen = len as f64;
    let mut v = 0.0;
    for i in 0..len {
        v += x[i];
    }
    ave[0] = v / flen;
    let newn = n + 1 - len;
    if newn > 1 {
        let mut k = len;
        let mut m = 0usize;
        for j in 1..newn {
            v += x[k] - x[m];
            ave[j] = v / flen;
            k += 1;
            m += 1;
        }
    }
}

/// stlfts — the cascading moving averages exactly.
fn stlfts(x: &[f64], n: usize, np: usize, trend: &mut [f64], work: &mut [f64]) {
    stlma(x, n, np, trend);
    // the second pass smooths the trend into work over n - np + 1 entries
    let mut tmp = vec![0.0f64; n];
    for (i, item) in tmp.iter_mut().take(n - np + 1).enumerate() {
        *item = trend[i];
    }
    stlma(&tmp, n - np + 1, np, work);
    let m = n - 2 * np + 2;
    let mut tmp2 = vec![0.0f64; n];
    for (i, item) in tmp2.iter_mut().take(m).enumerate() {
        *item = work[i];
    }
    let mut out3 = vec![0.0f64; n];
    stlma(&tmp2, m, 3, &mut out3);
    let written = m + 1 - 3;
    for (i, item) in out3.iter().take(written).enumerate() {
        trend[i] = *item;
    }
}

/// stlss — the per-cycle-position seasonal smoothing exactly.
#[allow(clippy::too_many_arguments)]
fn stlss(
    y: &[f64],
    n: usize,
    np: usize,
    ns: usize,
    isdeg: i32,
    nsjump: usize,
    use_rw: bool,
    rw: &[f64],
    season: &mut [f64],
    work1: &mut [f64],
    work2: &mut [f64],
    work3: &mut [f64],
    work4: &mut [f64],
) {
    for j in 0..np {
        let k = (n - (j + 1)) / np + 1;
        for i in 0..k {
            work1[i] = y[i * np + j];
        }
        if use_rw {
            for i in 0..k {
                work3[i] = rw[i * np + j];
            }
        }
        // stless output written starting at work2[1]
        let mut sub = vec![0.0f64; k + 2];
        stless(
            work1,
            k,
            ns,
            isdeg,
            nsjump,
            use_rw,
            work3,
            &mut sub[1..],
            work4,
        );
        work2[..sub.len()].copy_from_slice(&sub);
        let nright = ns.min(k);
        work2[0] = match stlest(work1, k, ns, isdeg, 0.0, 1, nright, work4, use_rw, work3) {
            Some(v) => v,
            None => work2[1],
        };
        let nleft = ((k as i64 + 1 - ns as i64).max(1)) as usize;
        work2[k + 1] = match stlest(
            work1,
            k,
            ns,
            isdeg,
            (k + 1) as f64,
            nleft,
            k,
            work4,
            use_rw,
            work3,
        ) {
            Some(v) => v,
            None => work2[k],
        };
        for m in 0..k + 2 {
            season[m * np + j] = work2[m];
        }
    }
}

/// stlstp — the inner iteration lattice exactly.
#[allow(clippy::too_many_arguments)]
fn stlstp(
    y: &[f64],
    n: usize,
    np: usize,
    ns: usize,
    nt: usize,
    nl: usize,
    isdeg: i32,
    itdeg: i32,
    ildeg: i32,
    nsjump: usize,
    ntjump: usize,
    nljump: usize,
    niter: usize,
    use_rw: bool,
    rw: &[f64],
    season: &mut [f64],
    trend: &mut [f64],
    work: &mut [f64],
) {
    let n2p = n + 2 * np;
    let mut work2 = vec![0.0f64; n2p];
    let mut work3 = vec![0.0f64; n2p];
    let mut work4 = vec![0.0f64; n2p];
    let mut work5 = vec![0.0f64; n2p];
    for _j in 1..=niter {
        for i in 0..n {
            work[i] = y[i] - trend[i];
        }
        // the C's positional mapping: y=work, season=work2, work1=work3,
        // work2=work4, work3=work5, work4=season — the real season array
        // serves as scratch exactly as the workspace discipline arranges
        stlss(
            work, n, np, ns, isdeg, nsjump, use_rw, rw, &mut work2, &mut work3, &mut work4,
            &mut work5, season,
        );
        stlfts(&work2, n2p, np, &mut work3, work);
        // stless over the first n entries of work3 into work, work5 workspace
        let mut seg = vec![0.0f64; n];
        seg[..n].copy_from_slice(&work3[..n]);
        let mut outl = vec![0.0f64; n];
        stless(
            &seg, n, nl, ildeg, nljump, false, &work4, &mut outl, &mut work5,
        );
        work[..n].copy_from_slice(&outl[..n]);
        for i in 0..n {
            season[i] = work2[np + i] - work[i];
        }
        for i in 0..n {
            work[i] = y[i] - season[i];
        }
        let mut seg2 = vec![0.0f64; n];
        seg2[..n].copy_from_slice(&work[..n]);
        stless(&seg2, n, nt, itdeg, ntjump, use_rw, rw, trend, &mut work3);
    }
}

/// GNU's partial-sort selection exactly as the Fortran-derived control
/// flow arranges it. This is deliberately not a mathematically correct
/// full sort or quickselect: the historical routine's stack and insertion
/// discipline determine which values occupy the requested order positions,
/// and STL's robust weights depend on that exact behavior.
fn psort_mid(values: &[f64], n: usize, mid: &[i32]) -> Vec<f64> {
    if n < 2 || mid.is_empty() {
        return Vec::new();
    }
    // The original uses Fortran indexing after pointer adjustment. Keep a
    // dummy zeroth element so every index below is the same integer index
    // as the C/Fortran control flow.
    let mut a = vec![f64::NEG_INFINITY; n + 2];
    a[1..=n].copy_from_slice(&values[..n]);
    let ni = mid.len();
    let mut ind = vec![0i32; ni + 1];
    ind[1..=ni].copy_from_slice(mid);

    let mut il = [0i32; 16];
    let mut iu = [0i32; 16];
    let mut indl = [0i32; 16];
    let mut indu = [0i32; 16];
    let mut jl = 1i32;
    let mut ju = ni as i32;
    let mut i = 1i32;
    let mut j = n as i32;
    let mut m = 0i32;
    indl[0] = 1;
    indu[0] = ni as i32;

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum State {
        Outer,
        Pop,
        Check,
        Partition,
        Insertion,
    }
    let mut state = State::Outer;
    loop {
        match state {
            State::Outer => {
                if i < j {
                    state = State::Partition;
                } else {
                    state = State::Pop;
                }
            }
            State::Pop => {
                loop {
                    m -= 1;
                    if m < 0 {
                        return mid.iter().map(|index| a[*index as usize]).collect();
                    }
                    let mi = m as usize;
                    i = il[mi];
                    j = iu[mi];
                    jl = indl[mi];
                    ju = indu[mi];
                    if jl <= ju {
                        break;
                    }
                }
                state = State::Check;
            }
            State::Check => {
                if j - i > 10 {
                    state = State::Partition;
                } else {
                    state = State::Insertion;
                }
            }
            State::Partition => {
                let mut k = i;
                let mut l = j;
                let ij = (i + j) / 2;
                let ij_us = ij as usize;
                let mut t = a[ij_us];
                let ii = i as usize;
                let jj = j as usize;
                if a[ii] > t {
                    a[ij_us] = a[ii];
                    a[ii] = t;
                    t = a[ij_us];
                }
                if a[jj] < t {
                    a[ij_us] = a[jj];
                    a[jj] = t;
                    t = a[ij_us];
                    if a[ii] > t {
                        a[ij_us] = a[ii];
                        a[ii] = t;
                        t = a[ij_us];
                    }
                }
                loop {
                    l -= 1;
                    if a[l as usize] <= t {
                        let tt = a[l as usize];
                        loop {
                            k += 1;
                            if a[k as usize].partial_cmp(&t) != Some(std::cmp::Ordering::Less) {
                                break;
                            }
                        }
                        if k > l {
                            break;
                        }
                        a[l as usize] = a[k as usize];
                        a[k as usize] = tt;
                    }
                }

                let mi = m as usize;
                indl[mi] = jl;
                indu[mi] = ju;
                let p1 = m as usize;
                m += 1;
                let mut goto_pop = false;
                if l - i <= j - k {
                    il[p1] = k;
                    iu[p1] = j;
                    j = l;
                    loop {
                        if jl > ju {
                            goto_pop = true;
                            break;
                        }
                        if ind[ju as usize] > j {
                            ju -= 1;
                        } else {
                            break;
                        }
                    }
                    indl[p1] = ju + 1;
                } else {
                    il[p1] = i;
                    iu[p1] = l;
                    i = k;
                    loop {
                        if jl > ju {
                            goto_pop = true;
                            break;
                        }
                        if ind[jl as usize] < i {
                            jl += 1;
                        } else {
                            break;
                        }
                    }
                    indu[p1] = jl - 1;
                }
                state = if goto_pop { State::Pop } else { State::Check };
            }
            State::Insertion => {
                if i != 1 {
                    i -= 1;
                    loop {
                        i += 1;
                        if i == j {
                            state = State::Pop;
                            break;
                        }
                        let t = a[(i + 1) as usize];
                        if a[i as usize] > t {
                            let mut k = i;
                            loop {
                                a[(k + 1) as usize] = a[k as usize];
                                k -= 1;
                                if t >= a[k as usize] {
                                    break;
                                }
                            }
                            a[(k + 1) as usize] = t;
                        }
                    }
                } else {
                    state = State::Outer;
                }
            }
        }
    }
}

/// stlrwt — the biweight robustness computation exactly as GNU arranges it.
fn stlrwt(y: &[f64], n: usize, fit: &[f64], rw: &mut [f64]) {
    for i in 0..n {
        rw[i] = (y[i] - fit[i]).abs();
    }
    let mid0 = n / 2 + 1;
    let mid1 = n - mid0 + 1;
    let selected = psort_mid(rw, n, &[mid0 as i32, mid1 as i32]);
    let cmad = (selected[0] + selected[1]) * 3.0;
    let c9 = cmad * 0.999;
    let c1 = cmad * 0.001;
    for i in 0..n {
        let r = (y[i] - fit[i]).abs();
        if r <= c1 {
            rw[i] = 1.0;
        } else if r <= c9 {
            let d2 = r / cmad;
            // AArch64 clang contracts GNU's `1. - d2 * d2` into a fused
            // negative multiply-subtract; keep the single-rounded lattice.
            let id2 = (-d2).mul_add(d2, 1.0);
            rw[i] = id2 * id2;
        } else {
            rw[i] = 0.0;
        }
    }
}

/// The stl entry point exactly as the .Fortran interface arranges.
/// Returns (rw, season, trend).
#[allow(clippy::too_many_arguments)]
pub fn stl(
    y: &[f64],
    np: usize,
    ns: usize,
    nt: usize,
    nl: usize,
    isdeg: i32,
    itdeg: i32,
    ildeg: i32,
    nsjump: usize,
    ntjump: usize,
    nljump: usize,
    ni: usize,
    no: usize,
) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
    let n = y.len();
    let mut trend = vec![0.0f64; n];
    let mut season = vec![0.0f64; n + 2 * np];
    let mut rw = vec![0.0f64; n];
    let mut use_rw = false;
    let mut newns = ns.max(3);
    let mut newnt = nt.max(3);
    let mut newnl = nl.max(3);
    if newns.is_multiple_of(2) {
        newns += 1;
    }
    if newnt.is_multiple_of(2) {
        newnt += 1;
    }
    if newnl.is_multiple_of(2) {
        newnl += 1;
    }
    let nperiod = np.max(2);
    let mut work = vec![0.0f64; 5 * (n + 2 * nperiod)];
    let mut k = 0usize;
    loop {
        stlstp(
            y,
            n,
            nperiod,
            newns,
            newnt,
            newnl,
            isdeg,
            itdeg,
            ildeg,
            nsjump,
            ntjump,
            nljump,
            ni,
            use_rw,
            &rw,
            &mut season,
            &mut trend,
            &mut work,
        );
        k += 1;
        if k > no {
            break;
        }
        for i in 0..n {
            work[i] = trend[i] + season[i];
        }
        let fit: Vec<f64> = work[..n].to_vec();
        stlrwt(y, n, &fit, &mut rw);
        use_rw = true;
    }
    if no == 0 {
        for i in 0..n {
            rw[i] = 1.0;
        }
    }
    (rw, season[..n].to_vec(), trend)
}
