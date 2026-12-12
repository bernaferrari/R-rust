//! K-means clustering kernels — AS 136 Hartigan-Wong (`kmns.f`),
//! Lloyd-Forgy (`kmeans_Lloyd`), and MacQueen (`kmeans_MacQueen`),
//! ported faithfully from GNU R's `src/library/stats/src/{kmns.f,kmeans.c}`.

use crate::blas_madd;

const BIG: f64 = 1.0e30;

/// Trace line emitted by `kmns` when `trace > 0`, formatted identically to
/// `kmns1` and `kmnsqpr` in `src/library/stats/src/kmeans.c`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KmnsTraceEvent {
    Optra {
        k: i32,
        iter: i32,
        indx: i32,
    },
    Qtran {
        istep: i32,
        icoun: i32,
        ncp: Vec<i32>,
        trace: i32,
    },
}

impl KmnsTraceEvent {
    pub fn format_gnu(&self) -> String {
        match self {
            Self::Optra { k, iter, indx } => {
                format!("KMNS(*, k={k}): iter={iter:3}, indx={indx}\n")
            }
            Self::Qtran {
                istep,
                icoun,
                ncp,
                trace,
            } => {
                let mut out = format!(" QTRAN(): istep={istep}, icoun={icoun}");
                if *trace >= 2 {
                    out.push_str(&format!(", NCP[1:{}]=", ncp.len()));
                    for &v in ncp {
                        out.push_str(&format!(" {v}"));
                    }
                }
                out.push('\n');
                out
            }
        }
    }
}

/// Mutable state passed into and updated by `kmns` (Hartigan-Wong AS 136).
pub struct KmnsState<'a> {
    pub a: &'a [f64],
    pub m: usize,
    pub n: usize,
    pub c: &'a mut [f64],
    pub k: usize,
    pub ic1: &'a mut [i32],
    pub ic2: &'a mut [i32],
    pub nc: &'a mut [i32],
    pub an1: &'a mut [f64],
    pub an2: &'a mut [f64],
    pub ncp: &'a mut [i32],
    pub d: &'a mut [f64],
    pub itran: &'a mut [i32],
    pub live: &'a mut [i32],
    pub iter: &'a mut i32,
    pub wss: &'a mut [f64],
    pub ifault: &'a mut i32,
}

/// AS 136 Hartigan-Wong algorithm (`SUBROUTINE KMNS` in `kmns.f`).
/// `a` is column-major `m x n`; `c` is column-major `k x n`.
pub fn kmns(s: &mut KmnsState<'_>) -> Vec<KmnsTraceEvent> {
    let mut trace_events = Vec::new();
    let m = s.m;
    let n = s.n;
    let k = s.k;
    let itrace = *s.ifault;
    let mut imaxqtr = s.itran[0];
    *s.ifault = 3;
    if k <= 1 || k >= m {
        return trace_events;
    }
    *s.ifault = 0;

    // For each point i, find its two closest centres, ic1[i] and ic2[i].
    for i in 0..m {
        s.ic1[i] = 1;
        s.ic2[i] = 2;
        let mut dt = [0.0f64; 2];
        for (il, slot) in dt.iter_mut().enumerate() {
            let mut sum = 0.0;
            for j in 0..n {
                let da = s.a[i + j * m] - s.c[il + j * k];
                sum += da * da;
            }
            *slot = sum;
        }
        if dt[0] > dt[1] {
            s.ic1[i] = 2;
            s.ic2[i] = 1;
            dt.swap(0, 1);
        }
        for l in 2..k {
            let mut db = 0.0;
            let mut exceeded = false;
            for j in 0..n {
                let dc = s.a[i + j * m] - s.c[l + j * k];
                db += dc * dc;
                if db >= dt[1] {
                    exceeded = true;
                    break;
                }
            }
            if exceeded {
                continue;
            }
            if db >= dt[0] {
                dt[1] = db;
                s.ic2[i] = (l + 1) as i32;
            } else {
                dt[1] = dt[0];
                s.ic2[i] = s.ic1[i];
                dt[0] = db;
                s.ic1[i] = (l + 1) as i32;
            }
        }
    }

    // Update cluster centres to be the average of points contained within them.
    s.nc[..k].fill(0);
    s.c[..(k * n)].fill(0.0);
    for i in 0..m {
        let l = (s.ic1[i] - 1) as usize;
        s.nc[l] += 1;
        for j in 0..n {
            s.c[l + j * k] += s.a[i + j * m];
        }
    }

    for l in 0..k {
        if s.nc[l] == 0 {
            *s.ifault = 1;
            return trace_events;
        }
        let aa = f64::from(s.nc[l]);
        for j in 0..n {
            s.c[l + j * k] /= aa;
        }
        s.an2[l] = aa / (aa + 1.0);
        s.an1[l] = if aa > 1.0 { aa / (aa - 1.0) } else { BIG };
        s.itran[l] = 1;
        s.ncp[l] = -1;
    }

    let max_iter = *s.iter;
    let mut indx: i32 = 0;
    let mut ij = 1i32;
    let mut converged = false;

    while ij <= max_iter {
        optra(s, &mut indx);

        if itrace > 0 {
            trace_events.push(KmnsTraceEvent::Optra {
                k: k as i32,
                iter: ij,
                indx,
            });
        }

        if indx == m as i32 {
            converged = true;
            break;
        }

        qtran(s, &mut indx, itrace, &mut imaxqtr, &mut trace_events);

        if imaxqtr < 0 {
            *s.ifault = 4;
            converged = true;
            break;
        }

        if k == 2 {
            converged = true;
            break;
        }

        s.ncp[..k].fill(0);
        ij += 1;
    }

    if !converged {
        *s.ifault = 2;
    }
    *s.iter = ij;

    // Recompute cluster centres and within-cluster sum of squares.
    s.wss[..k].fill(0.0);
    s.c[..(k * n)].fill(0.0);

    for i in 0..m {
        let ii = (s.ic1[i] - 1) as usize;
        for j in 0..n {
            s.c[ii + j * k] += s.a[i + j * m];
        }
    }

    for j in 0..n {
        for l in 0..k {
            s.c[l + j * k] /= f64::from(s.nc[l]);
        }
        for i in 0..m {
            let ii = (s.ic1[i] - 1) as usize;
            let da = s.a[i + j * m] - s.c[ii + j * k];
            s.wss[ii] += da * da;
        }
    }

    trace_events
}

fn optra(s: &mut KmnsState<'_>, indx: &mut i32) {
    let m = s.m;
    let n = s.n;
    let k = s.k;
    let m_i = m as i32;

    for l in 0..k {
        if s.itran[l] == 1 {
            s.live[l] = m_i + 1;
        }
    }

    for i in 0..m {
        let i1 = (i + 1) as i32;
        *indx += 1;
        let l1 = (s.ic1[i] - 1) as usize;
        let mut l2 = (s.ic2[i] - 1) as usize;
        let ll = l2;

        if s.nc[l1] != 1 {
            if s.ncp[l1] != 0 {
                let mut de = 0.0;
                for j in 0..n {
                    let df = s.a[i + j * m] - s.c[l1 + j * k];
                    de += df * df;
                }
                s.d[i] = de * s.an1[l1];
            }

            let mut da = 0.0;
            for j in 0..n {
                let db = s.a[i + j * m] - s.c[l2 + j * k];
                da += db * db;
            }
            let mut r2 = da * s.an2[l2];

            for l in 0..k {
                if (i1 >= s.live[l1] && i1 >= s.live[l]) || l == l1 || l == ll {
                    continue;
                }
                let rr = r2 / s.an2[l];
                let mut dc = 0.0;
                let mut skip = false;
                for j in 0..n {
                    let dd = s.a[i + j * m] - s.c[l + j * k];
                    dc += dd * dd;
                    if dc >= rr {
                        skip = true;
                        break;
                    }
                }
                if !skip {
                    r2 = dc * s.an2[l];
                    l2 = l;
                }
            }

            if r2 >= s.d[i] {
                s.ic2[i] = (l2 + 1) as i32;
            } else {
                *indx = 0;
                s.live[l1] = m_i + i1;
                s.live[l2] = m_i + i1;
                s.ncp[l1] = i1;
                s.ncp[l2] = i1;
                let al1 = f64::from(s.nc[l1]);
                let alw = al1 - 1.0;
                let al2 = f64::from(s.nc[l2]);
                let alt = al2 + 1.0;
                for j in 0..n {
                    s.c[l1 + j * k] = blas_madd(s.c[l1 + j * k], al1, -s.a[i + j * m]) / alw;
                    s.c[l2 + j * k] = blas_madd(s.c[l2 + j * k], al2, s.a[i + j * m]) / alt;
                }
                s.nc[l1] -= 1;
                s.nc[l2] += 1;
                s.an2[l1] = alw / al1;
                s.an1[l1] = if alw > 1.0 { alw / (alw - 1.0) } else { BIG };
                s.an1[l2] = alt / al2;
                s.an2[l2] = alt / (alt + 1.0);
                s.ic1[i] = (l2 + 1) as i32;
                s.ic2[i] = (l1 + 1) as i32;
            }
        }

        if *indx == m_i {
            return;
        }
    }

    for l in 0..k {
        s.itran[l] = 0;
        s.live[l] -= m_i;
    }
}

fn qtran(
    s: &mut KmnsState<'_>,
    indx: &mut i32,
    itrace: i32,
    imaxqtr: &mut i32,
    trace_events: &mut Vec<KmnsTraceEvent>,
) {
    let m = s.m;
    let n = s.n;
    let k = s.k;
    let m_i = m as i32;

    let mut icoun: i32 = 0;
    let mut istep: i32 = 0;

    loop {
        for i in 0..m {
            if itrace > 0 && istep >= 1 && i == 0 {
                trace_events.push(KmnsTraceEvent::Qtran {
                    istep,
                    icoun,
                    ncp: s.ncp[..k].to_vec(),
                    trace: itrace,
                });
            }
            icoun += 1;
            istep += 1;
            if istep >= *imaxqtr {
                *imaxqtr = -1;
                return;
            }
            let l1 = (s.ic1[i] - 1) as usize;
            let l2 = (s.ic2[i] - 1) as usize;

            if s.nc[l1] != 1 {
                if istep <= s.ncp[l1] {
                    let mut da = 0.0;
                    for j in 0..n {
                        let db = s.a[i + j * m] - s.c[l1 + j * k];
                        da += db * db;
                    }
                    s.d[i] = da * s.an1[l1];
                }

                if istep < s.ncp[l1] || istep < s.ncp[l2] {
                    let r2 = s.d[i] / s.an2[l2];
                    let mut dd = 0.0;
                    let mut skip = false;
                    for j in 0..n {
                        let de = s.a[i + j * m] - s.c[l2 + j * k];
                        dd += de * de;
                        if dd >= r2 {
                            skip = true;
                            break;
                        }
                    }
                    if !skip {
                        icoun = 0;
                        *indx = 0;
                        s.itran[l1] = 1;
                        s.itran[l2] = 1;
                        s.ncp[l1] = istep + m_i;
                        s.ncp[l2] = istep + m_i;
                        let al1 = f64::from(s.nc[l1]);
                        let alw = al1 - 1.0;
                        let al2 = f64::from(s.nc[l2]);
                        let alt = al2 + 1.0;
                        for j in 0..n {
                            s.c[l1 + j * k] =
                                blas_madd(s.c[l1 + j * k], al1, -s.a[i + j * m]) / alw;
                            s.c[l2 + j * k] = blas_madd(s.c[l2 + j * k], al2, s.a[i + j * m]) / alt;
                        }
                        s.nc[l1] -= 1;
                        s.nc[l2] += 1;
                        s.an2[l1] = alw / al1;
                        s.an1[l1] = if alw > 1.0 { alw / (alw - 1.0) } else { BIG };
                        s.an1[l2] = alt / al2;
                        s.an2[l2] = alt / (alt + 1.0);
                        s.ic1[i] = (l2 + 1) as i32;
                        s.ic2[i] = (l1 + 1) as i32;
                    }
                }
            }

            if icoun == m_i {
                return;
            }
        }
    }
}

/// Mutable state for `kmeans_lloyd` and `kmeans_macqueen`.
pub struct KmeansSimpleState<'a> {
    pub x: &'a [f64],
    pub n: usize,
    pub p: usize,
    pub cen: &'a mut [f64],
    pub k: usize,
    pub cl: &'a mut [i32],
    pub maxiter: &'a mut i32,
    pub nc: &'a mut [i32],
    pub wss: &'a mut [f64],
}

/// Lloyd-Forgy algorithm (`kmeans_Lloyd` in `kmeans.c`).
pub fn kmeans_lloyd(s: &mut KmeansSimpleState<'_>) {
    let n = s.n;
    let p = s.p;
    let k = s.k;
    let maxiter = *s.maxiter;
    s.cl[..n].fill(-1);

    let mut iter = 0i32;
    while iter < maxiter {
        let mut updated = false;
        for i in 0..n {
            let mut best = f64::INFINITY;
            let mut inew = 1i32;
            for j in 0..k {
                let mut dd = 0.0;
                for c in 0..p {
                    let tmp = s.x[i + n * c] - s.cen[j + k * c];
                    dd += tmp * tmp;
                }
                if dd < best {
                    best = dd;
                    inew = (j + 1) as i32;
                }
            }
            if s.cl[i] != inew {
                updated = true;
                s.cl[i] = inew;
            }
        }
        if !updated {
            break;
        }
        s.cen[..(k * p)].fill(0.0);
        s.nc[..k].fill(0);
        for i in 0..n {
            let it = (s.cl[i] - 1) as usize;
            s.nc[it] += 1;
            for c in 0..p {
                s.cen[it + c * k] += s.x[i + c * n];
            }
        }
        for j in 0..(k * p) {
            s.cen[j] /= f64::from(s.nc[j % k]);
        }
        iter += 1;
    }

    *s.maxiter = iter + 1;
    s.wss[..k].fill(0.0);
    for i in 0..n {
        let it = (s.cl[i] - 1) as usize;
        for c in 0..p {
            let tmp = s.x[i + n * c] - s.cen[it + k * c];
            s.wss[it] += tmp * tmp;
        }
    }
}

/// MacQueen algorithm (`kmeans_MacQueen` in `kmeans.c`).
pub fn kmeans_macqueen(s: &mut KmeansSimpleState<'_>) {
    let n = s.n;
    let p = s.p;
    let k = s.k;
    let maxiter = *s.maxiter;

    for i in 0..n {
        let mut best = f64::INFINITY;
        let mut inew = 1i32;
        for j in 0..k {
            let mut dd = 0.0;
            for c in 0..p {
                let tmp = s.x[i + n * c] - s.cen[j + k * c];
                dd += tmp * tmp;
            }
            if dd < best {
                best = dd;
                inew = (j + 1) as i32;
            }
        }
        if s.cl[i] != inew {
            s.cl[i] = inew;
        }
    }

    s.cen[..(k * p)].fill(0.0);
    s.nc[..k].fill(0);
    for i in 0..n {
        let it = (s.cl[i] - 1) as usize;
        s.nc[it] += 1;
        for c in 0..p {
            s.cen[it + c * k] += s.x[i + c * n];
        }
    }
    for j in 0..(k * p) {
        s.cen[j] /= f64::from(s.nc[j % k]);
    }

    let mut iter = 0i32;
    while iter < maxiter {
        let mut updated = false;
        for i in 0..n {
            let mut best = f64::INFINITY;
            let mut inew = 0usize;
            for j in 0..k {
                let mut dd = 0.0;
                for c in 0..p {
                    let tmp = s.x[i + n * c] - s.cen[j + k * c];
                    dd += tmp * tmp;
                }
                if dd < best {
                    best = dd;
                    inew = j;
                }
            }
            let iold = (s.cl[i] - 1) as usize;
            if iold != inew {
                updated = true;
                s.cl[i] = (inew + 1) as i32;
                s.nc[iold] -= 1;
                s.nc[inew] += 1;
                for c in 0..p {
                    s.cen[iold + k * c] +=
                        (s.cen[iold + k * c] - s.x[i + n * c]) / f64::from(s.nc[iold]);
                    s.cen[inew + k * c] +=
                        (s.x[i + n * c] - s.cen[inew + k * c]) / f64::from(s.nc[inew]);
                }
            }
        }
        if !updated {
            break;
        }
        iter += 1;
    }

    *s.maxiter = iter + 1;
    s.wss[..k].fill(0.0);
    for i in 0..n {
        let it = (s.cl[i] - 1) as usize;
        for c in 0..p {
            let tmp = s.x[i + n * c] - s.cen[it + k * c];
            s.wss[it] += tmp * tmp;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn near_coincident_centers_follow_gnu_transfer_limit() {
        // PR 15364, reg-tests-1c.R. Fix the center order so NCP columns
        // do not depend on the order sampled by the R wrapper.
        let mut a = [-0.4 - 1.11e-16; 20];
        a[..5].fill(-0.4);
        a[19] = -0.5;
        let mut centers = [a[0], a[5], a[19]];
        let mut counts = [0; 3];
        let mut iter = 10;
        let mut fault = 2;
        let events = kmns(&mut KmnsState {
            a: &a,
            m: 20,
            n: 1,
            c: &mut centers,
            k: 3,
            ic1: &mut [0; 20],
            ic2: &mut [0; 20],
            nc: &mut counts,
            an1: &mut [0.0; 3],
            an2: &mut [0.0; 3],
            ncp: &mut [0; 3],
            d: &mut [0.0; 20],
            itran: &mut [1000, 0, 0, 0],
            live: &mut [0; 3],
            iter: &mut iter,
            wss: &mut [0.0; 3],
            ifault: &mut fault,
        });
        if crate::FUSED_BLAS {
            assert_eq!((iter, fault, counts), (2, 0, [18, 1, 1]));
            assert_eq!(events.len(), 2);
            assert_eq!(events[0].format_gnu(), "KMNS(*, k=3): iter=  1, indx=2\n");
            assert_eq!(events[1].format_gnu(), "KMNS(*, k=3): iter=  2, indx=20\n");
        } else {
            assert_eq!((iter, fault, counts), (1, 4, [12, 7, 1]));
            assert_eq!(events.len(), 50);
            assert_eq!(events[0].format_gnu(), "KMNS(*, k=3): iter=  1, indx=7\n");
            assert_eq!(
                events[1].format_gnu(),
                " QTRAN(): istep=20, icoun=6, NCP[1:3]= 34 34 -1\n"
            );
            assert_eq!(
                events[49].format_gnu(),
                " QTRAN(): istep=980, icoun=7, NCP[1:3]= 993 993 -1\n"
            );
        }
    }

    #[test]
    fn kmns_hartigan_wong_trace_and_clusters_match_gnu() {
        // Simple 2D 6-point dataset clustered into 2 groups
        let a = [
            0.0, 0.1, 0.2, 10.0, 10.1, 10.2, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
        ];
        let mut c = [0.0, 10.0, 0.0, 0.0];
        let mut ic1 = [0; 6];
        let mut ic2 = [0; 6];
        let mut nc = [0; 2];
        let mut an1 = [0.0; 2];
        let mut an2 = [0.0; 2];
        let mut ncp = [0; 2];
        let mut d = [0.0; 6];
        let mut itran = [300, 0, 0];
        let mut live = [0; 2];
        let mut iter = 10;
        let mut wss = [0.0; 2];
        let mut ifault = 1;
        let events = kmns(&mut KmnsState {
            a: &a,
            m: 6,
            n: 2,
            c: &mut c,
            k: 2,
            ic1: &mut ic1,
            ic2: &mut ic2,
            nc: &mut nc,
            an1: &mut an1,
            an2: &mut an2,
            ncp: &mut ncp,
            d: &mut d,
            itran: &mut itran,
            live: &mut live,
            iter: &mut iter,
            wss: &mut wss,
            ifault: &mut ifault,
        });
        assert_eq!(ifault, 0);
        assert_eq!(iter, 1);
        assert_eq!(ic1, [1, 1, 1, 2, 2, 2]);
        assert_eq!(
            events,
            vec![KmnsTraceEvent::Optra {
                k: 2,
                iter: 1,
                indx: 6
            }]
        );
        assert_eq!(events[0].format_gnu(), "KMNS(*, k=2): iter=  1, indx=6\n");
    }
}
