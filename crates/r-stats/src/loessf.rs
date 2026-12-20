//! The exact port of Cleveland's loessf.f computational core — the vertex
//! tessellation, tricube-weighted QR fits, Hermite blending interpolation,
//! and the leverage machinery exactly as the Fortran arranges them. All
//! internal indexing follows the Fortran one-based discipline over
//! column-major arrays; the rounding order is preserved statement for
//! statement so the values match GNU bit-for-bit.

#![allow(clippy::useless_vec)]
// Fortran fixed workspaces are intentionally vector-shaped in this port.
// The one-based index arithmetic is the translation's documentation:
// zero/one coefficients pin the connectivity-slot dimensions exactly as
// the Fortran arranges them, and range loops over the strided arrays keep
// the original DO-loop shape.
#![allow(clippy::needless_range_loop, clippy::identity_op, clippy::erasing_op)]

/// ifloor — Fortran's integer-floor exactly as the helper arranges.
fn ifloor(x: f64) -> i64 {
    x.floor() as i64
}

/// ehg106 — the partial selection rearranging pi[il..ir] so pi[k] holds the
/// k-smallest of p[pi] exactly as the quickselect pivoting arranges. One-
/// based positions il/ir/k over the one-based pi permutation.
pub fn ehg106(il: usize, ir: usize, k: usize, p: &[f64], pi: &mut [usize]) {
    // pi is one-based in the Fortran sense: index 0 unused by callers here;
    // this port indexes pi with the one-based positions directly, expecting
    // pi to carry n+1 entries with entry 0 ignored.
    let mut l = il;
    let mut r = ir;
    while l < r {
        let t = p[pi[k]];
        let mut i = l;
        let mut j = r;
        pi.swap(l, k);
        if t < p[pi[r]] {
            pi.swap(l, r);
        }
        while i < j {
            pi.swap(i, j);
            i += 1;
            j -= 1;
            while p[pi[i]] < t {
                i += 1;
            }
            while t < p[pi[j]] {
                j -= 1;
            }
        }
        if p[pi[l]] == t {
            pi.swap(l, j);
        } else {
            j += 1;
            pi.swap(r, j);
        }
        if j <= k {
            l = j + 1;
        }
        if k <= j {
            r = j - 1;
        }
    }
}

/// ehg126 — the bounding-box vertex construction: corners expanded by the
/// 0.5-percent mu exactly as the Fortran, the interior vertices of the
/// vc-cube filled by the bit-reversal ordering.
pub fn ehg126(d: usize, n: usize, vc: usize, x: &[f64], v: &mut [f64], nvmax: usize) {
    // x is n×d column-major; v is nvmax×d column-major exactly as the
    // Fortran leading dimension arranges it.
    let machin = f64::MAX; // d1mach(2) — the largest magnitude exactly.
    for k in 1..=d {
        let mut alpha = machin;
        let mut beta = -machin;
        for i in 1..=n {
            let t = x[(i - 1) + (k - 1) * n];
            alpha = alpha.min(t);
            beta = beta.max(t);
        }
        let mu = 0.005 * (beta - alpha).max(1e-10 * alpha.abs().max(beta.abs()) + 1e-30);
        alpha -= mu;
        beta += mu;
        v[(k - 1) * nvmax] = alpha; // v(1,k)
        v[(vc - 1) + (k - 1) * nvmax] = beta; // v(vc,k)
    }
    // Remaining vertices: the bit-reversal ordering exactly as the Fortran,
    // with j carrying across the dimension loop and halved by integer
    // division after each coordinate.
    for i in 2..vc {
        let mut j = i - 1;
        for k in 1..=d {
            let source = 1 + (j % 2) * (vc - 1);
            v[(i - 1) + (k - 1) * nvmax] = v[(source - 1) + (k - 1) * nvmax];
            j = (j as f64 / 2.0) as usize;
        }
    }
}

/// The tessellation state exactly as the Fortran workspace arranges it.
pub struct Tess {
    pub nvmax: usize,
    pub ncmax: usize,
    pub vc: usize,
    pub d: usize,
    pub n: usize,
    pub nv: usize,
    pub nc: usize,
    pub v: Vec<f64>,    // nvmax × d column-major vertex coordinates
    pub a: Vec<i64>,    // ncmax — split dimension or zero for leaf
    pub xi: Vec<f64>,   // ncmax — split value
    pub lo: Vec<i64>,   // ncmax — lower child pointer chain
    pub hi: Vec<i64>,   // ncmax — upper child pointer chain
    pub c: Vec<i64>,    // vc × ncmax column-major vertex indices per cell
    pub vhit: Vec<i64>, // nvmax — owning cell or zero
}

impl Tess {
    pub fn new(d: usize, n: usize) -> Self {
        let nvmax = 200usize.max(n);
        Self::with_capacity(d, n, nvmax, nvmax)
    }

    fn with_capacity(d: usize, n: usize, nvmax: usize, ncmax: usize) -> Self {
        let vc = 1usize << d;
        Tess {
            nvmax,
            ncmax,
            vc,
            d,
            n,
            nv: 0,
            nc: 1,
            v: vec![0.0; nvmax * d],
            a: vec![0; ncmax + 1],
            xi: vec![0.0; ncmax + 1],
            lo: vec![0; ncmax + 1],
            hi: vec![0; ncmax + 1],
            c: vec![0; vc * (ncmax + 1)],
            vhit: vec![0; nvmax + 1],
        }
    }
    /// v(i,k) one-based exactly as the Fortran array.
    pub fn vv(&self, i: usize, k: usize) -> f64 {
        self.v[(i - 1) + (k - 1) * self.nvmax]
    }
    pub fn set_vv(&mut self, i: usize, k: usize, val: f64) {
        self.v[(i - 1) + (k - 1) * self.nvmax] = val;
    }
    /// c(i,j) one-based over the vc×ncmax column-major layout.
    pub fn cc(&self, i: usize, j: usize) -> i64 {
        self.c[(i - 1) + (j - 1) * self.vc]
    }
    pub fn set_cc(&mut self, i: usize, j: usize, val: i64) {
        self.c[(i - 1) + (j - 1) * self.vc] = val;
    }
}

/// ehg129 — per-dimension spread of the points indexed pi[l..=u].
fn ehg129(l: usize, u: usize, d: usize, x: &[f64], pi: &[usize], n: usize, sigma: &mut [f64]) {
    let machin = f64::MAX;
    for k in 1..=d {
        let mut alpha = machin;
        let mut beta = -machin;
        for i in l..=u {
            let t = x[(pi[i] - 1) + (k - 1) * n];
            alpha = alpha.min(t);
            beta = beta.max(t);
        }
        sigma[k] = beta - alpha;
    }
}

/// ehg125 — vertex propagation across a split: for each corner of the parent
/// cell the child-corner correspondence exactly as the Fortran arranges, new
/// vertices appended at the split coordinate and matched against existing.
/// Here specialized structure follows the general algorithm with the
/// (r, 0:1, s) connectivity unrolled exactly.
fn ehg125(tess: &mut Tess, p: usize, k: usize, t: f64, r: usize, s: usize) {
    // f/l/u are the (r, 0:1, s) connectivity views into the c arrays of the
    // parent and its two children exactly as ehg124 arranges the call:
    // f = c(1,p), l = c(1,lo(p)), u = c(1,hi(p)) with the indexing
    // f(i,j0,j) = c-style position — the Fortran treats the vc vertex list
    // as r × 2 × s. Position of (i, j0, j) one-based: i + (j0)*r + (j-1)*r*2.
    let nv_start = tess.nv;
    let mut h = nv_start;
    let lo_p = tess.lo[p] as usize;
    let hi_p = tess.hi[p] as usize;
    for i in 1..=r {
        for j in 1..=s {
            h += 1;
            // The vertex: copy parent's corner f(i,0,j), override coordinate k.
            let f_idx = i + 0 * r + (j - 1) * r * 2; // one-based position in the vertex list
            let fv = tess.cc(f_idx, p) as usize;
            for i3 in 1..=tess.d {
                let val = tess.vv(fv, i3);
                tess.set_vv(h, i3, val);
            }
            tess.set_vv(h, k, t);
            // Match against existing vertices exactly as the nested scan.
            let mut m = 1usize;
            let mut matched = false;
            while m <= tess.nv && !matched {
                matched = tess.vv(m, 1) == tess.vv(h, 1);
                let mut mm = 2usize;
                while matched && mm <= tess.d {
                    matched = tess.vv(m, mm) == tess.vv(h, mm);
                    mm += 1;
                }
                m += 1;
            }
            m -= 1;
            if matched {
                h -= 1;
            } else {
                m = h;
                tess.vhit[m] = p as i64;
            }
            // Connectivity: l(i,0,j)=f(i,0,j); l(i,1,j)=m; u(i,0,j)=m; u(i,1,j)=f(i,1,j).
            let f0 = tess.cc(i + 0 * r + (j - 1) * r * 2, p);
            let f1 = tess.cc(i + 1 * r + (j - 1) * r * 2, p);
            tess.set_cc(i + 0 * r + (j - 1) * r * 2, lo_p, f0);
            tess.set_cc(i + 1 * r + (j - 1) * r * 2, lo_p, m as i64);
            tess.set_cc(i + 0 * r + (j - 1) * r * 2, hi_p, m as i64);
            tess.set_cc(i + 1 * r + (j - 1) * r * 2, hi_p, f1);
        }
    }
    tess.nv = h;
}

/// ehg124 — the recursive tessellation exactly as the Fortran arranges it:
/// position-indexed splitting over the permutation pi at the median count,
/// the tie-avoidance offset scan, leaf conditions on count fc and diameter
/// fd. pi is one-based with n+1 entries.
pub fn ehg124(tess: &mut Tess, x: &[f64], pi: &mut [usize], ntol: i64, fd: f64) {
    let d = tess.d;
    let n = tess.n;
    let dd = d; // active dimension count — all coordinates active here.
    let mut p = 1usize;
    let mut l = 1usize;
    let mut u = n;
    tess.lo[p] = l as i64;
    tess.hi[p] = u as i64;
    loop {
        if p > tess.nc {
            break;
        }
        // Diameter across active coordinates exactly.
        let mut diam = 0.0;
        for i4 in 1..=dd {
            let diag =
                tess.vv(tess.cc(tess.vc, p) as usize, i4) - tess.vv(tess.cc(1, p) as usize, i4);
            diam += diag * diag;
        }
        diam = diam.sqrt();
        // Leaf conditions exactly as the Fortran arranges: count within the
        // tolerance, diameter within the cell fraction, or workspace
        // exhaustion — the capacity test comparing vertex count exactly.
        let mut leaf = if ((u as i64 - l as i64) + 1) <= ntol {
            true
        } else {
            diam <= fd
        };
        if !leaf {
            leaf = if tess.ncmax < tess.nc + 2 {
                true
            } else {
                (tess.nvmax as f64) < tess.nv as f64 + tess.vc as f64 / 2.0
            };
        }
        if !leaf {
            // Spread scan and the median-position split exactly.
            let mut sigma = vec![0.0f64; d + 1];
            ehg129(l, u, d, x, pi, n, &mut sigma);
            let mut k = 1usize;
            for kk in 2..=dd {
                if sigma[kk] > sigma[k] {
                    k = kk;
                }
            }
            // idamax semantics: first position of the maximum.
            let mut best = 1usize;
            for kk in 1..=dd {
                if sigma[kk] > sigma[best] {
                    best = kk;
                }
            }
            k = best;
            let mut m = ((l + u) as f64 / 2.0) as i64 as usize; // int((l+u)/2) truncation — positive so floor
            // Sort x(1,k) positions l..u at median m exactly.
            let xcol: Vec<f64> = {
                // ehg106 operates on p(1, pi(i)) with the x column values.
                let mut col = vec![0.0f64; n + 1];
                for i in 1..=n {
                    col[i] = x[(i - 1) + (k - 1) * n];
                }
                col
            };
            ehg106(l, u, m, &xcol, pi);
            // Tie-avoidance offset scan exactly as the Fortran.
            let mut offset: i64 = 0;
            loop {
                let pos = m as i64 + offset;
                if pos >= u as i64 || pos < l as i64 {
                    break;
                }
                let (lower, check, upper) = if offset < 0 {
                    (l, pos as usize, pos as usize)
                } else {
                    (pos as usize + 1, pos as usize + 1, u)
                };
                // ehg106(lower, upper, check, x(1,k), pi) — re-selection.
                let xcol2: Vec<f64> = {
                    let mut col = vec![0.0f64; n + 1];
                    for i in 1..=n {
                        col[i] = x[(i - 1) + (k - 1) * n];
                    }
                    col
                };
                ehg106(lower, upper, check, &xcol2, pi);
                let xv1 = x[(pi[(m as i64 + offset) as usize] - 1) + (k - 1) * n];
                let xv2 = x[(pi[(m as i64 + offset + 1) as usize] - 1) + (k - 1) * n];
                if xv1 == xv2 {
                    offset = -offset;
                    if offset >= 0 {
                        offset += 1;
                    }
                    continue;
                } else {
                    m = (m as i64 + offset) as usize;
                    break;
                }
            }
            // Leaf checks against the cell corners exactly.
            let c1v = tess.vv(tess.cc(1, p) as usize, k);
            let cvcv = tess.vv(tess.cc(tess.vc, p) as usize, k);
            let xm = x[(pi[m] - 1) + (k - 1) * n];
            if c1v == xm {
                leaf = true;
            } else {
                leaf = cvcv == xm;
            }
            if !leaf {
                tess.a[p] = k as i64;
                tess.xi[p] = xm;
                tess.nc += 1;
                let nc1 = tess.nc;
                tess.lo[p] = nc1 as i64;
                tess.lo[nc1] = l as i64;
                tess.hi[nc1] = m as i64;
                tess.nc += 1;
                let nc2 = tess.nc;
                tess.hi[p] = nc2 as i64;
                tess.lo[nc2] = (m + 1) as i64;
                tess.hi[nc2] = u as i64;
                // Vertex propagation exactly.
                let r = 1usize << (k - 1);
                let s = 1usize << (d - k);
                ehg125(tess, p, k, xm, r, s);
            }
        }
        if leaf {
            tess.a[p] = 0;
        }
        p += 1;
        if p > tess.ncmax {
            break;
        }
        l = tess.lo[p] as usize;
        u = tess.hi[p] as usize;
    }
}

/// The per-vertex fit result exactly as ehg127 arranges: the coefficient
/// surface s(0:od) with the constant term first, plus the QR factorization
/// the leverage machinery consumes.
pub struct FitResult {
    pub value: f64,
    pub derivs: Vec<f64>, // derivative coefficients per active coordinate
    pub b: Vec<f64>,      // nf×k column-major QR factored design matrix
    pub qraux: Vec<f64>,
    pub jpvt: Vec<i64>,
    pub w: Vec<f64>,     // the nf weights exactly as the tricube×case blend
    pub psi: Vec<usize>, // one-based permutation — the neighborhood ordering
    pub sigma: Vec<f64>, // R-diagonal magnitudes — the singular values proxy
    pub u_mat: Vec<f64>, // 15×15 — the un-permutation machinery values
    pub e_mat: Vec<f64>, // 15×15
    pub sing: bool,
}

/// Repeated weighted unit responses for one local fit. Once the SVD and
/// any exact influence rows are complete, the diagonal of R is dead. Restore
/// the Householder heads there once, instead of copying a column per point.
struct Leverage {
    fit: FitResult,
    eta: Vec<f64>,
    k: usize,
    finite_first: bool,
}

impl Leverage {
    fn new(mut fit: FitResult, k: usize) -> Self {
        let n = fit.w.len() - 1;
        for j in 0..k.min(n.saturating_sub(1)) {
            fit.b[j * n + j] = fit.qraux[j + 1];
        }
        let finite_first = fit.b[..n].iter().all(|v| v.is_finite());
        Self {
            fit,
            eta: vec![0.0; n],
            k,
            finite_first,
        }
    }

    // DQRSL job=1000 for w(p)e_p. Only the first k entries feed Uᵀ.
    fn project(&mut self, p: usize) {
        let n = self.eta.len();
        let weight = self.fit.w[p];
        self.eta.fill(0.0);
        self.eta[p - 1] = weight;
        for j in 0..self.k.min(n.saturating_sub(1)) {
            let v = &self.fit.b[j * n + j..(j + 1) * n];
            let head = v[0];
            if head == 0.0 {
                continue;
            }
            let y = &mut self.eta[j..];
            // Initially there is just one nonzero product. Fall back for
            // non-finite columns (Inf * 0) and signed zero products.
            let dot = if j == 0 && self.finite_first && v[p - 1] * weight != 0.0 {
                v[p - 1] * weight
            } else if cfg!(target_arch = "wasm32") {
                v[1..]
                    .iter()
                    .zip(&y[1..])
                    .fold(head * y[0], |sum, (&a, &b)| sum + a * b)
            } else {
                crate::linpack::ddot_indexed(v.len(), v, 0, 1, y, 0, 1)
            };
            // Later reflectors need the full tail, but the last one only
            // contributes its leading entry to the requested prefix.
            let len = if j + 1 == self.k { 1 } else { v.len() };
            crate::linpack::daxpy_indexed(len, -dot / head, v, 0, 1, y, 0, 1);
        }
    }

    fn coefficients(&mut self, p: usize, out: &mut [f64]) {
        use crate::linpack::ddot_indexed;
        self.project(p);
        let fit = &self.fit;
        let k = self.k;
        let tol = fit.sigma[0] * (100.0 * f64::EPSILON);
        let mut gamma = [0.0; 15];
        for j in 0..k {
            if tol < fit.sigma[j] {
                gamma[j] = ddot_indexed(k, &fit.u_mat, j * 15, 1, &self.eta, 0, 1) / fit.sigma[j];
            }
        }
        for (j, val) in out.iter_mut().enumerate() {
            *val = if j < k {
                ddot_indexed(k, &fit.e_mat, j, 15, &gamma, 0, 1)
            } else {
                0.0
            };
        }
    }
}

/// ehg127 — the tricube-weighted local polynomial fit at q exactly as the
/// Fortran arranges: the nf-nearest window by Euclidean distance over active
/// coordinates, weights sqrt(rw × tricube³), the design matrix in the cdeg
/// column ordering, dqrdc decomposition, and the coefficient extraction.
/// Specialized for kernel=1 (tricube), no parametric terms, degree ≤ 2 —
/// the shapes the R front-end produces.
#[allow(clippy::too_many_arguments)] // parameter list mirrors Fortran loessf ehg127 signature
pub fn ehg127(
    q: &[f64],
    n: usize,
    d: usize,
    nf: usize,
    f: f64,
    x: &[f64],
    psi: &mut [usize],
    y: &[f64],
    rw: &[f64],
    k: usize,
    dd: usize,
    tdeg: i64,
    cdeg: &[i64],
) -> FitResult {
    // dist — squared distance over the first dd coordinates exactly.
    let mut dist = vec![0.0f64; n + 1];
    for j in 1..=dd {
        let i4 = q[j - 1];
        for i3 in 1..=n {
            let xv = x[(i3 - 1) + (j - 1) * n];
            let dx = xv - i4;
            dist[i3] = crate::kernel_madd(dx, dx, dist[i3]);
        }
    }
    ehg106(1, n, nf, &dist, psi);
    let rho = dist[psi[nf]] * f64::max(1.0, f);
    // Weights exactly: sqrt(rw × (1 - (dist/rho)^{3/2}³)³) — the Fortran
    // computes w = sqrt(dist/rho) then sqrt(rw×(1-w³)³).
    let mut w = vec![0.0f64; nf + 1];
    for i3 in 1..=nf {
        w[i3] = (dist[psi[i3]] / rho).sqrt();
    }
    for i3 in 1..=nf {
        // AArch64 gfortran contracts the final multiplication of w³ with
        // the subtraction, then evaluates the integer outer cube as the
        // left-associated multiplication chain.
        let w2 = w[i3] * w[i3];
        let tri = crate::kernel_madd(-w2, w[i3], 1.0);
        let tri3 = (tri * tri) * tri;
        w[i3] = (rw[psi[i3]] * tri3).sqrt();
    }
    // Design matrix columns exactly as the cdeg ordering arranges: the
    // intercept first, then linear terms of active coordinates, then the
    // squared terms of degree-2 coordinates, then cross products.
    let mut b = vec![0.0f64; nf * k.max(1)];
    let mut column = 1usize;
    for i3 in 1..=nf {
        b[(i3 - 1) + (column - 1) * nf] = w[i3];
    }
    if tdeg >= 1 {
        for j in 1..=d {
            if cdeg[j - 1] >= 1 {
                column += 1;
                let i5 = q[j - 1];
                for i3 in 1..=nf {
                    b[(i3 - 1) + (column - 1) * nf] = w[i3] * (x[(psi[i3] - 1) + (j - 1) * n] - i5);
                }
            }
        }
    }
    if tdeg >= 2 {
        // GNU emits each coordinate's square and then its cross products
        // before advancing to the next coordinate. This ordering determines
        // the coefficient positions and therefore every downstream stride.
        for j in 1..=d {
            if cdeg[j - 1] >= 1 {
                if cdeg[j - 1] >= 2 {
                    column += 1;
                    let i6 = q[j - 1];
                    for i3 in 1..=nf {
                        let dx = x[(psi[i3] - 1) + (j - 1) * n] - i6;
                        b[(i3 - 1) + (column - 1) * nf] = w[i3] * dx * dx;
                    }
                }
                for jj in (j + 1)..=d {
                    if cdeg[jj - 1] >= 1 {
                        column += 1;
                        let i7 = q[j - 1];
                        let i8 = q[jj - 1];
                        for i3 in 1..=nf {
                            b[(i3 - 1) + (column - 1) * nf] = w[i3]
                                * (x[(psi[i3] - 1) + (j - 1) * n] - i7)
                                * (x[(psi[i3] - 1) + (jj - 1) * n] - i8);
                        }
                    }
                }
            }
        }
    }
    // The right-hand side exactly: w × y in the neighborhood ordering.
    let mut eta = vec![0.0f64; nf];
    for i3 in 1..=nf {
        eta[i3 - 1] = w[i3] * y[psi[i3]];
    }

    // GNU recomputes the coefficient count inside the degree-2 column loop.
    let kfit = column;
    // Equilibrate every design column by its Euclidean norm exactly as the
    // Fortran scalar accumulation arranges. gfortran contracts the multiply
    // in the running sum on AArch64.
    let mut colnor = vec![0.0f64; 16];
    for j in 1..=kfit {
        let mut scal = 0.0;
        for i3 in 1..=nf {
            let value = b[(i3 - 1) + (j - 1) * nf];
            scal = crate::kernel_madd(value, value, scal);
        }
        scal = scal.sqrt();
        if scal > 0.0 {
            for i3 in 1..=nf {
                b[(i3 - 1) + (j - 1) * nf] /= scal;
            }
            colnor[j] = scal;
        } else {
            colnor[j] = 1.0;
        }
    }

    // dqrdc job=0 (no pivoting), then dqrsl job=1000 overwriting eta with
    // Qᵀ eta. The upper triangle of the factored design matrix seeds the
    // fixed-leading-dimension 15 SVD input exactly as GNU arranges.
    let mut qraux = vec![0.0f64; 16];
    crate::linpack::dqrdc_job0(&mut b, nf, nf, kfit, &mut qraux);
    crate::linpack::dqrsl_qty(&b, nf, nf, kfit, &qraux, &mut eta);

    let mut u_mat = vec![0.0f64; 15 * 15];
    for i in 1..=kfit {
        for j in i..=kfit {
            u_mat[(i - 1) + (j - 1) * 15] = b[(i - 1) + (j - 1) * nf];
        }
    }
    let mut sigma1 = vec![0.0f64; 16];
    let mut superd = vec![0.0f64; 16];
    let mut e_mat = vec![0.0f64; 15 * 15];
    let mut svd_work = vec![0.0f64; 16];
    let info = crate::linpack::dsvdc_xu(
        &mut u_mat,
        15,
        kfit,
        kfit,
        &mut sigma1,
        &mut superd,
        &mut e_mat,
        15,
        &mut svd_work,
        21,
    );
    let sing = info != 0;
    let tol = sigma1[1] * (100.0 * f64::EPSILON);

    // Undo the column equilibration on the rows of V exactly.
    for j in 1..=kfit {
        let scale = colnor[j];
        for i3 in 1..=kfit {
            let index = (j - 1) + (i3 - 1) * 15;
            e_mat[index] /= scale;
        }
    }

    // dgamma(j) = U(:,j)ᵀ eta / sigma(j), with the pseudoinverse zeroing
    // below-or-equal the LINPACK tolerance exactly.
    let mut dgamma = vec![0.0f64; 16];
    for j in 1..=kfit {
        dgamma[j] = if tol < sigma1[j] {
            crate::linpack::ddot_indexed(kfit, &u_mat, (j - 1) * 15, 1, &eta, 0, 1) / sigma1[j]
        } else {
            0.0
        };
    }
    let mut coef = vec![0.0f64; kfit.max(1)];
    for j in 0..kfit {
        // e(j+1,·) is a row of V with stride 15 in column-major storage.
        coef[j] = crate::linpack::ddot_indexed(kfit, &e_mat, j, 15, &dgamma, 1, 1);
    }
    let value = coef.first().copied().unwrap_or(0.0);
    let mut derivs = vec![0.0f64; d];
    let mut col = 1usize;
    if tdeg >= 1 {
        for j in 1..=d {
            if cdeg[j - 1] >= 1 {
                derivs[j - 1] = coef.get(col).copied().unwrap_or(0.0);
                col += 1;
            }
        }
    }
    let sigma = sigma1[1..=15].to_vec();
    let jpvt = vec![0i64; kfit];
    FitResult {
        value,
        derivs,
        b,
        qraux,
        jpvt,
        w,
        psi: psi.to_vec(),
        sigma,
        u_mat,
        e_mat,
        sing,
    }
}

// Cubic Hermite weights for one coordinate of a leaf.
struct Blend {
    phi0: f64,
    phi1: f64,
    psi0: f64,
    psi1: f64,
    width: f64,
}

impl Blend {
    fn new(z: f64, lo: f64, hi: f64) -> Self {
        let width = hi - lo;
        let h = (z - lo) / width;
        Self {
            phi0: (1.0 - h).powi(2) * (1.0 + 2.0 * h),
            phi1: h.powi(2) * (3.0 - 2.0 * h),
            psi0: h * (1.0 - h).powi(2),
            psi1: h.powi(2) * (h - 1.0),
            width,
        }
    }

    fn eval(&self, left: f64, right: f64, dl: f64, dr: f64) -> f64 {
        // Preserve gfortran's three fused operations and rounded addends.
        let value = self.phi0.mul_add(left, self.phi1 * right);
        let deriv = self.psi0.mul_add(dl, self.psi1 * dr);
        deriv.mul_add(self.width, value)
    }
}

/// ehg128 — the multilinear Hermite blending evaluation exactly as the
/// Fortran arranges: descend to the leaf containing z, then recursive
/// corner-pair blending from the deepest coordinate outward with the cubic
/// Hermite basis and the derivative terms scaled by the cell width.
/// vval is (d+1)×nvmax column-major: row 0 the fitted values, rows 1..d the
/// partial derivatives per vertex. Answers the interpolated value.
pub fn ehg128(z: &[f64], d: usize, tess: &Tess, vval: &[f64]) -> f64 {
    // Descend exactly as the Fortran's t-stack walk.
    let mut j = 1usize;
    while tess.a[j] != 0 {
        let aj = tess.a[j] as usize;
        j = if z[aj - 1] <= tess.xi[j] {
            tess.lo[j] as usize
        } else {
            tess.hi[j] as usize
        };
    }
    // Load the cell-corner values exactly as the vc-cube arranges.
    let vc = tess.vc;
    let ll = tess.cc(1, j) as usize;
    let ur = tess.cc(vc, j) as usize;
    if d == 1 {
        // A line has only two endpoints and no intermediate cube to store.
        let left = (ll - 1) * 2;
        let right = (ur - 1) * 2;
        return Blend::new(z[0], tess.vv(ll, 1), tess.vv(ur, 1)).eval(
            vval[left],
            vval[right],
            vval[left + 1],
            vval[right + 1],
        );
    }
    let mut g = vec![vec![0.0f64; vc + 1]; d + 1];
    for i12 in 1..=vc {
        let cv = tess.cc(i12, j) as usize;
        for i11 in 0..=d {
            g[i11][i12] = vval[i11 + (cv - 1) * (d + 1)];
        }
    }
    let mut lg = vc;
    // Blend from the deepest coordinate inward exactly.
    for i in (1..=d).rev() {
        let blend = Blend::new(z[i - 1], tess.vv(ll, i), tess.vv(ur, i));
        lg /= 2;
        for ig in 1..=lg {
            g[0][ig] = blend.eval(g[0][ig], g[0][ig + lg], g[i][ig], g[i][ig + lg]);
            for ii in 1..i {
                g[ii][ig] = blend.phi0 * g[ii][ig] + blend.phi1 * g[ii][ig + lg];
            }
        }
    }
    g[0][1]
}

/// ehg137 — the leaf descent collecting every leaf overlapping z exactly as
/// the Fortran arranges; for points strictly interior this is the single
/// containing leaf, at split boundaries both sides.
pub fn ehg137(z: &[f64], tess: &Tess) -> Vec<usize> {
    let mut leaf = Vec::new();
    let mut pstack = [0usize; 21];
    let mut stackt = 0usize;
    let mut p = 1i64;
    while p > 0 {
        let pu = p as usize;
        if tess.a[pu] == 0 {
            leaf.push(pu);
            if stackt >= 1 {
                p = pstack[stackt] as i64;
            } else {
                p = 0;
            }
            stackt = stackt.saturating_sub(1);
        } else {
            let aj = tess.a[pu] as usize;
            if z[aj - 1] == tess.xi[pu] {
                stackt += 1;
                if stackt <= 20 {
                    pstack[stackt] = tess.hi[pu] as usize;
                }
                p = tess.lo[pu];
            } else if z[aj - 1] <= tess.xi[pu] {
                p = tess.lo[pu];
            } else {
                p = tess.hi[pu];
            }
        }
    }
    leaf
}

/// The complete loess fit state exactly as the Fortran workspace arranges.
pub struct LoessState {
    pub tess: Tess,
    pub vval: Vec<f64>, // (d+1) × nvmax column-major vertex fit surface
    pub lf: Vec<f64>,   // (d+1) × nvmax × nf leverage coefficients
    pub lq: Vec<usize>, // nvmax × nf neighborhood indices one-based padded
    pub nf: usize,
    pub f: f64,
    pub n: usize,
    pub d: usize,
    pub k: usize, // coefficient count per fit
    pub fitted: Vec<f64>,
    pub diagonal: Vec<f64>,
    pub trl: f64,
    pub delta1: f64,
    pub delta2: f64,
    pub lmat: Vec<f64>, // n×n hat matrix for the exact statistics
}

/// The interpolate/exact fit exactly as loess_raw arranges it: lowesb fits
/// the tessellation vertices with leverage accumulation, lowesl builds the
/// hat matrix, lowesc answers the delta statistics, lowese evaluates the
/// fitted surface at the data points.
pub fn loess_fit_exact(
    xs: &[f64],
    ys: &[f64],
    weights: &[f64],
    span: f64,
    degree: usize,
    cell: f64,
) -> LoessState {
    loess_fit_exact_multi(xs, xs.len(), 1, ys, weights, span, degree, cell)
}

/// The multivariate interpolate/exact fit. x is the Fortran n×d column-major
/// predictor layout; the one-dimensional wrapper above is the identical
/// special case and remains the bitwise reference path.
#[allow(clippy::too_many_arguments)] // parameter list mirrors Fortran loessf fit entrypoint
pub fn loess_fit_exact_multi(
    xcm_input: &[f64],
    n: usize,
    d: usize,
    ys: &[f64],
    weights: &[f64],
    span: f64,
    degree: usize,
    cell: f64,
) -> LoessState {
    interpolate(
        xcm_input,
        (n, d),
        ys,
        weights,
        (span, degree, cell),
        FitWork::Exact,
    )
}

/// Only exact statistics consume the n-by-n hat matrix. The default
/// approximation needs the diagonal alone, and robust refits need neither.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum FitWork {
    Surface,
    Diagonal,
    Exact,
}

pub(crate) fn interpolate(
    xcm_input: &[f64],
    (n, d): (usize, usize),
    ys: &[f64],
    weights: &[f64],
    (span, degree, cell): (f64, usize, f64),
    work: FitWork,
) -> LoessState {
    let vc = 1usize << d;
    let nf = n.min((n as f64 * span + 1e-5).floor() as usize);
    let k = match degree {
        0 => 1,
        1 => d + 1,
        _ => ((d + 2) * (d + 1)) / 2,
    };
    // x in column-major n×d for the worker functions.
    let xcm: Vec<f64> = xcm_input[..n * d].to_vec();
    let mut tess = Tess::new(d, n);
    // ehg126 bounding box exactly.
    let nvmax = tess.nvmax;
    ehg126(d, n, vc, &xcm, &mut tess.v, nvmax);
    tess.nv = vc;
    // Initial cell: corners are vertices 1..vc exactly as ehg131 arranges.
    for j in 1..=vc {
        tess.set_cc(j, 1, j as i64);
    }
    // fd — the diameter tolerance exactly as the workspace arranges: wv(3)
    // is zero-initialized and never written, so the diameter condition never
    // triggers and splitting stops purely at the ntol count.
    let fd = 0.0;
    // pi — the identity permutation one-based.
    let mut pi: Vec<usize> = (0..=n).collect();
    // lowesb passes fc = ifloor(n × wv(2)), and loess_raw stores the
    // already-multiplied span×cell control in wv(2). This is deliberately
    // not floor(n×cell): the span factor is part of GNU's leaf threshold.
    let ntol = ifloor(n as f64 * span * cell).max(1);
    ehg124(&mut tess, &xcm, &mut pi, ntol, fd);
    // Vertex fits exactly as ehg139 arranges: each vertex once, in order.
    let nv = tess.nv;
    let mut vval = vec![0.0f64; (d + 1) * tess.nvmax];
    let cdeg = vec![degree as i64; d];
    let mut ycm = vec![0.0f64; n + 1];
    ycm[1..n + 1].copy_from_slice(&ys[..n]);
    let mut rwcm = vec![0.0f64; n + 1];
    rwcm[1..n + 1].copy_from_slice(&weights[..n]);
    // Per-vertex fits with the leverage accumulation exactly.
    let mut diagonal = vec![0.0f64; n + 1];
    // lf/lq — the per-vertex coefficient storage exactly as setlf arranges.
    let nvmax_cap = tess.nvmax;
    let (mut lf, mut lq) = if work == FitWork::Exact {
        (
            vec![0.0f64; (d + 1) * tess.nvmax * nf],
            vec![0usize; tess.nvmax * nf + tess.nvmax],
        )
    } else {
        (Vec::new(), Vec::new())
    };
    // ehg139 initializes psi once before the vertex loop. The partially
    // sorted permutation is deliberately carried from one vertex to the
    // next; that state changes the tie ordering and therefore downstream
    // rounding even when the same neighborhood is selected.
    let mut psi: Vec<usize> = (0..=n).collect();
    for l in 1..=nv {
        let q: Vec<f64> = (1..=d).map(|j| tess.vv(l, j)).collect();
        let fit = ehg127(
            &q,
            n,
            d,
            nf,
            span,
            &xcm,
            &mut psi,
            &ycm,
            &rwcm,
            k,
            d,
            degree as i64,
            &cdeg,
        );
        vval[0 + (l - 1) * (d + 1)] = fit.value;
        for j in 0..d {
            vval[(j + 1) + (l - 1) * (d + 1)] = fit.derivs[j];
        }
        if work == FitWork::Surface {
            continue;
        }
        if work == FitWork::Exact {
            // lq(l,·) — the neighborhood indices exactly as setlf arranges.
            for i5 in 1..=nf {
                lq[(l - 1) * nf + i5] = fit.psi[i5];
            }
            // lf — ehg139's exact setlf construction. For each right singular
            // direction j, seed eta with the j-th column of U in its first k
            // positions, transform it by Q through DQRSL job=10000, scale by
            // sigma⁺w, then accumulate V sigma⁺ Uᵀ Qᵀ W neighbor rows. The j/i/i5
            // loop order is significant: the Fortran accumulates lf in precisely
            // this order and contracts the multiply into the existing sum.
            let tol = fit.sigma[0] * (100.0 * f64::EPSILON);
            for j in 1..=k {
                let mut eta = vec![0.0f64; nf];
                for i5 in 1..=k {
                    eta[i5 - 1] = fit.u_mat[(i5 - 1) + (j - 1) * 15];
                }
                crate::linpack::dqrsl_qy(&fit.b, nf, nf, k, &fit.qraux, &mut eta);
                let scale = if tol < fit.sigma[j - 1] {
                    1.0 / fit.sigma[j - 1]
                } else {
                    0.0
                };
                for i5 in 1..=nf {
                    eta[i5 - 1] *= scale * fit.w[i5];
                }
                for i in 1..=nf {
                    let i7 = eta[i - 1];
                    for i5 in 0..=d {
                        let idx = i5 + (l - 1) * (d + 1) + (i - 1) * (d + 1) * nvmax_cap;
                        if i5 < k {
                            let ev = fit.e_mat[i5 + (j - 1) * 15];
                            lf[idx] = ev.mul_add(i7, lf[idx]);
                        } else {
                            lf[idx] = 0.0;
                        }
                    }
                }
            }
        }
        // diagl — ehg139's leverage accumulation exactly in shape: invert
        // the neighborhood permutation, visit the leaves touching this
        // vertex, and add this vertex's own-response contribution for each
        // leaf member in vertex order. Only vertex l is active. Its entire
        // coefficient slice is overwritten on each visit.
        let mut phi = vec![0usize; n + 1];
        for i in 1..=nf {
            phi[fit.psi[i]] = i;
        }
        let leaves = ehg137(&q, &tess);
        let mut leverage = Leverage::new(fit, k);
        let mut zi = vec![0.0; d];
        let mut vval2_diag = vec![0.0f64; (d + 1) * tess.nvmax];
        for leaf in leaves {
            let lo_pos = tess.lo[leaf] as usize;
            let hi_pos = tess.hi[leaf] as usize;
            for ii in lo_pos..=hi_pos {
                let point = pi[ii];
                let p = phi[point];
                if p != 0 {
                    // ehg139 does not reuse the lf array for the diagonal.
                    // It recomputes this neighbor's pseudoinverse response:
                    // eta starts as w(i)e_i, DQRSL job=1000 applies Qᵀ, then
                    // DGAMMA and the row-wise V contraction form vval2. The
                    // multiplication order differs from lf accumulation and
                    // is significant at one-ulp level.
                    let start = (l - 1) * (d + 1);
                    leverage.coefficients(p, &mut vval2_diag[start..start + d + 1]);
                    for (j, coord) in zi.iter_mut().enumerate() {
                        *coord = xcm[point - 1 + j * n];
                    }
                    let term = ehg128(&zi, d, &tess, &vval2_diag);
                    diagonal[point] += term;
                }
            }
        }
    }
    let (lmat, trl, delta1, delta2) = if work == FitWork::Exact {
        // lowesl/ehg191 — the hat matrix exactly: row j of L answers the
        // interpolation-weighted combination of the per-vertex influences for
        // data point j.
        let mut lmat = vec![0.0f64; n * n]; // column-major as lowesc consumes
        for j in 1..=n {
            // vval2 — the per-vertex influence of point j exactly as ehg191
            // arranges: lf values where point j is neighbor p of the vertex fit.
            let mut vval2 = vec![0.0f64; (d + 1) * tess.nvmax];
            for i in 1..=nv {
                // scan p=nf..1 for lq(i,p)==j exactly as the Fortran backward scan
                let mut p = nf;
                while p >= 1 && lq[(i - 1) * nf + p] != j {
                    p -= 1;
                }
                if p >= 1 && lq[(i - 1) * nf + p] == j {
                    for i1 in 0..=d {
                        vval2[i1 + (i - 1) * (d + 1)] =
                            lf[i1 + (i - 1) * (d + 1) + (p - 1) * (d + 1) * nvmax_cap];
                    }
                }
            }
            // l(i,j) = ehg128(x_i) over the influence surface exactly.
            for i in 1..=n {
                let zi: Vec<f64> = (1..=d).map(|j| xcm[(i - 1) + (j - 1) * n]).collect();
                let lv = ehg128(&zi, d, &tess, &vval2);
                lmat[(i - 1) + (j - 1) * n] = lv;
            }
        }
        // lowesc — the delta statistics exactly.
        let (trl, delta1, delta2) = lowesc(&mut lmat, n);
        (lmat, trl, delta1, delta2)
    } else {
        (Vec::new(), 0.0, 0.0, 0.0)
    };
    // lowese — the fitted surface at the data points exactly.
    let mut fitted = vec![0.0f64; n];
    let mut zi = vec![0.0; d];
    for i in 0..n {
        for (j, coord) in zi.iter_mut().enumerate() {
            *coord = xcm[i + j * n];
        }
        fitted[i] = ehg128(&zi, d, &tess, &vval);
    }
    LoessState {
        tess,
        vval,
        lf,
        lq,
        nf,
        f: span,
        n,
        d,
        k,
        fitted,
        diagonal: diagonal[1..].to_vec(),
        trl,
        delta1,
        delta2,
        lmat,
    }
}

/// lowesc — the covariance-form statistics exactly as the Fortran arranges:
/// L -= I, LL = L Lᵀ through the symmetric accumulation, the diagonal traces
/// answering trl and delta1, the row-column contraction answering delta2.
pub fn lowesc(l: &mut [f64], n: usize) -> (f64, f64, f64) {
    // l column-major n×n.
    let at = |i: usize, j: usize| (i - 1) + (j - 1) * n;
    for i in 1..=n {
        l[at(i, i)] -= 1.0;
    }
    let mut ll = vec![0.0f64; n * n];
    for i in 1..=n {
        for j in 1..=i {
            // ddot over row i and row j — stride n exactly as Fortran columns
            let mut acc = 0.0;
            for m in 1..=n {
                acc += l[at(i, m)] * l[at(j, m)];
            }
            ll[at(i, j)] = acc;
        }
    }
    for i in 1..=n {
        for j in (i + 1)..=n {
            ll[at(i, j)] = ll[at(j, i)];
        }
    }
    for i in 1..=n {
        l[at(i, i)] += 1.0;
    }
    let mut trl = 0.0;
    let mut delta1 = 0.0;
    for i in 1..=n {
        trl += l[at(i, i)];
        delta1 += ll[at(i, i)];
    }
    let mut delta2 = 0.0;
    for i in 1..=n {
        // ddot(n, ll(i,1), n, ll(1,i), 1) — row i of ll against column i.
        let mut acc = 0.0;
        for m in 1..=n {
            acc += ll[at(i, m)] * ll[at(m, i)];
        }
        delta2 += acc;
    }
    (trl, delta1, delta2)
}

/// lowesw — the bisquare robustness weights exactly as the Fortran arranges:
/// the median absolute residual scaled by 6 (the even-count pair averaged
/// and scaled by 3), weights (1-(r/cmad)²)² inside the threshold and zero
/// beyond, the minimum normal scale and the two endpoint cutoffs from lowesw.
pub fn lowesw(resid: &[f64]) -> Vec<f64> {
    let n = resid.len();
    if n == 0 {
        return Vec::new();
    }
    // Median of |resid| exactly as the quickselect ordering arranges.
    let rw: Vec<f64> = resid.iter().map(|r| r.abs()).collect();
    let mut pi: Vec<usize> = (0..=n).collect();
    let nh = (n as f64 / 2.0).floor() as usize + 1;
    {
        // ehg106 over one-based padded rw exactly.
        let mut rwp = vec![0.0f64; n + 1];
        rwp[1..n + 1].copy_from_slice(&rw[..n]);
        ehg106(1, n, nh, &rwp, &mut pi);
        let cmad = if (n - nh) + 1 < nh {
            ehg106(1, nh - 1, nh - 1, &rwp, &mut pi);
            3.0 * (rwp[pi[nh]] + rwp[pi[nh - 1]])
        } else {
            6.0 * rwp[pi[nh]]
        };
        if cmad < f64::MIN_POSITIVE {
            return vec![1.0; n];
        }
        rw.into_iter()
            .map(|abs_resid| {
                if abs_resid > cmad * 0.999 {
                    0.0
                } else if abs_resid > cmad * 0.001 {
                    let r = abs_resid / cmad;
                    let t = 1.0 - r * r;
                    t * t
                } else {
                    1.0
                }
            })
            .collect()
    }
}

/// The weighted variant exactly as the robustness iterations arrange: the
/// effective response weights are the elementwise product of the case
/// weights and the bisquare robustness weights.
pub fn loess_fit_exact_weighted(
    xs: &[f64],
    ys: &[f64],
    case_weights: &[f64],
    robust: &[f64],
    span: f64,
    degree: usize,
    cell: f64,
) -> LoessState {
    let effective: Vec<f64> = case_weights
        .iter()
        .zip(robust.iter())
        .map(|(a, b)| a * b)
        .collect();
    loess_fit_exact(xs, ys, &effective, span, degree, cell)
}

/// The hat-matrix row at an arbitrary point z exactly as lowesl arranges it
/// for prediction: the per-vertex influence surface integrated through the
/// blending interpolation. Answers L(z, j) for each data point j.
pub fn hat_row_at(state: &LoessState, z: &[f64], n: usize) -> Vec<f64> {
    let d = state.d;
    let nv = state.tess.nv;
    let nvmax_cap = state.tess.nvmax;
    let nf = state.nf;
    let mut row = vec![0.0f64; n];
    for j in 1..=n {
        let mut vval2 = vec![0.0f64; (d + 1) * nvmax_cap];
        for i in 1..=nv {
            let mut pp = nf;
            while pp >= 1 && state.lq[(i - 1) * nf + pp] != j {
                pp -= 1;
            }
            if pp >= 1 && state.lq[(i - 1) * nf + pp] == j {
                for i1 in 0..=d {
                    vval2[i1 + (i - 1) * (d + 1)] =
                        state.lf[i1 + (i - 1) * (d + 1) + (pp - 1) * (d + 1) * nvmax_cap];
                }
            }
        }
        row[j - 1] = ehg128(z, d, &state.tess, &vval2);
    }
    row
}

/// predict_at — the fitted surface at arbitrary points exactly as lowese
/// arranges the evaluation.
pub fn predict_at(state: &LoessState, z: &[f64]) -> f64 {
    ehg128(z, state.d, &state.tess, &state.vval)
}

/// The direct-surface fit exactly as ehg136 arranges it: every evaluation
/// point receives its own exact weighted fit with no tree interpolation.
/// Answers the fitted values and the leverage rows — the influence of each
/// neighbor's response on the fit exactly as the QR coefficients arrange.
pub fn direct_fit(
    xs: &[f64],
    ys: &[f64],
    rw: &[f64],
    span: f64,
    degree: usize,
    points: &[f64],
) -> (Vec<f64>, Vec<Vec<f64>>) {
    let n = xs.len();
    let d = 1usize;
    let nf = n.min((n as f64 * span + 1e-5).floor() as usize);
    let k = match degree {
        0 => 1,
        1 => d + 1,
        _ => ((d + 2) * (d + 1)) / 2,
    };
    let cdeg = vec![degree as i64; d];
    let mut ycm = vec![0.0f64; n + 1];
    ycm[1..n + 1].copy_from_slice(&ys[..n]);
    let mut rwcm = vec![0.0f64; n + 1];
    rwcm[1..n + 1].copy_from_slice(&rw[..n]);
    let mut fits = Vec::with_capacity(points.len());
    let mut rows = Vec::with_capacity(points.len());
    for &z in points {
        let q = vec![z];
        let mut psi: Vec<usize> = (0..=n).collect();
        let fit = ehg127(
            &q,
            n,
            d,
            nf,
            span,
            xs,
            &mut psi,
            &ycm,
            &rwcm,
            k,
            d,
            degree as i64,
            &cdeg,
        );
        fits.push(fit.value);
        // The leverage row exactly: the influence of each response on the
        // intercept coefficient, nonzero over the neighborhood only.
        let mut row = vec![0.0f64; n];
        let mut leverage = Leverage::new(fit, k);
        for i6 in 1..=nf {
            let index = leverage.fit.psi[i6] - 1;
            leverage.coefficients(i6, std::slice::from_mut(&mut row[index]));
        }
        rows.push(row);
    }
    (fits, rows)
}

/// Rebuild a tessellation from loess_prune's portable representation exactly
/// as ehg169 arranges: regenerate the bounding cube corners, then replay the
/// recorded split dimensions and split values through ehg125. The result is
/// the connectivity needed by lowese/ehg128 after a loess_ifit grow.
pub fn rebuild_tess(parameter: &[i32], a: &[i32], xi: &[f64], vert: &[f64]) -> Option<Tess> {
    let &[dim, observations, corners, cells, vertices, _, _] = parameter else {
        return None;
    };
    if !(1..=4).contains(&dim)
        || observations <= 0
        || corners != 1 << dim
        || cells <= 0
        || vertices < corners
    {
        return None;
    }
    let (d, vc, nc, nv) = (
        dim as usize,
        corners as usize,
        cells as usize,
        vertices as usize,
    );
    if a.len() != nc
        || xi.len() != nc
        || vert.len() != 2 * d
        || nv > vc.checked_add((nc / 2).checked_mul(vc / 2)?)?
    {
        return None;
    }
    // Only the pruned surface is needed for prediction. ehg125 temporarily
    // appends up to half a cell's corners before matching existing vertices.
    let mut tess = Tess::with_capacity(d, observations as usize, nv.checked_add(vc / 2)?, nc);
    // Endpoint vertices exactly as bbox: vertex 1 lower in every coordinate,
    // vertex vc upper in every coordinate.
    for k in 1..=d {
        tess.set_vv(1, k, vert[k - 1]);
        tess.set_vv(vc, k, vert[(k - 1) + d]);
    }
    // Interior cube vertices use the same bit-reversal copy as ehg126.
    for i in 2..vc {
        let mut j = i - 1;
        for k in 1..=d {
            let src = 1 + (j % 2) * (vc - 1);
            let val = tess.vv(src, k);
            tess.set_vv(i, k, val);
            j = ifloor(j as f64 / 2.0) as usize;
        }
    }
    tess.nv = vc;
    tess.nc = nc;
    for j in 1..=vc {
        tess.set_cc(j, 1, j as i64);
    }
    let mut mc = 1usize;
    for p in 1..=nc {
        let ap = a[p - 1];
        if p > mc || !(0..=dim).contains(&ap) {
            return None;
        }
        tess.a[p] = ap as i64;
        tess.xi[p] = xi[p - 1];
        if ap != 0 {
            if nc - mc < 2 {
                return None;
            }
            let k = ap as usize;
            mc += 1;
            let lo_child = mc;
            tess.lo[p] = lo_child as i64;
            mc += 1;
            let hi_child = mc;
            tess.hi[p] = hi_child as i64;
            let r = 1usize << (k - 1);
            let ss = 1usize << (d - k);
            let split = tess.xi[p];
            ehg125(&mut tess, p, k, split, r, ss);
            if tess.nv > nv {
                return None;
            }
        }
    }
    (mc == nc && tess.nv == nv).then_some(tess)
}

/// ehg136 direct evaluation with the full leverage rows exactly as the
/// Fortran arranges them. x and each evaluation point use the column-major
/// n×d/m×d layout at the call boundary; this lower-level form accepts each
/// query as one coordinate vector. psi is initialized once and carried over
/// the evaluation loop, exactly as ehg136's tie-ordering state arranges.
#[allow(clippy::too_many_arguments)] // parameter list mirrors Fortran loessf direct-fit signature
pub fn direct_fit_rows_multi(
    xcm: &[f64],
    n: usize,
    d: usize,
    ys: &[f64],
    rw: &[f64],
    span: f64,
    degree: usize,
    queries: &[Vec<f64>],
) -> (Vec<f64>, Vec<Vec<f64>>) {
    let nf = n.min((n as f64 * span + 1e-5).floor() as usize);
    let k = match degree {
        0 => 1,
        1 => d + 1,
        _ => ((d + 2) * (d + 1)) / 2,
    };
    let cdeg = vec![degree as i64; d];
    let mut ycm = vec![0.0f64; n + 1];
    ycm[1..n + 1].copy_from_slice(&ys[..n]);
    let mut rwcm = vec![0.0f64; n + 1];
    rwcm[1..n + 1].copy_from_slice(&rw[..n]);
    let mut psi: Vec<usize> = (0..=n).collect();
    let mut fits = Vec::with_capacity(queries.len());
    let mut rows = Vec::with_capacity(queries.len());
    for q in queries {
        let fit = ehg127(
            q,
            n,
            d,
            nf,
            span,
            xcm,
            &mut psi,
            &ycm,
            &rwcm,
            k,
            d,
            degree as i64,
            &cdeg,
        );
        fits.push(fit.value);
        let mut row = vec![0.0f64; n];
        let tol = fit.sigma[0] * (100.0 * f64::EPSILON);
        for j in 1..=k {
            // In ehg136 the U factor is named e and the V factor g. Seed
            // eta with U(:,j), transform by Q, scale by sigma⁺w, and then
            // scatter V(1,j)×eta into the original observation ordering.
            let mut eta = vec![0.0f64; nf];
            for i1 in 1..=k {
                eta[i1 - 1] = fit.u_mat[(i1 - 1) + (j - 1) * 15];
            }
            crate::linpack::dqrsl_qy(&fit.b, nf, nf, k, &fit.qraux, &mut eta);
            let scale = if tol < fit.sigma[j - 1] {
                1.0 / fit.sigma[j - 1]
            } else {
                0.0
            };
            for i1 in 1..=nf {
                eta[i1 - 1] *= scale * fit.w[i1];
            }
            let gv = fit.e_mat[(j - 1) * 15];
            for i in 1..=nf {
                let pos = fit.psi[i] - 1;
                row[pos] = gv.mul_add(eta[i - 1], row[pos]);
            }
        }
        rows.push(row);
    }
    (fits, rows)
}

/// lowesp — the pseudovalues exactly as the Fortran arranges: the median
/// absolute weighted residual scaling, the bisquare-form weights, the
/// normalization, and the adjusted values the symmetric family's scale
/// estimate consumes.
pub fn lowesp(y: &[f64], yhat: &[f64], pwgts: &[f64], rwgts: &[f64]) -> Vec<f64> {
    let n = y.len();
    let mut ytilde = vec![0.0f64; n + 1];
    let mut pi: Vec<usize> = (0..=n).collect();
    for i in 1..=n {
        ytilde[i] = (y[i - 1] - yhat[i - 1]).abs() * pwgts[i - 1].sqrt();
    }
    let m = (n as f64 / 2.0).floor() as usize + 1;
    ehg106(1, n, m, &ytilde, &mut pi);
    let mad = if (n - m) + 1 < m {
        ehg106(1, m - 1, m - 1, &ytilde, &mut pi);
        (ytilde[pi[m - 1]] + ytilde[pi[m]]) / 2.0
    } else {
        ytilde[pi[m]]
    };
    // c = (6×mad)²/5 exactly as the Fortran arranges — the divisor carries
    // the squared scaling directly and the weights never clamp.
    let c = (6.0 * mad).powi(2) / 5.0;
    let mut out = vec![0.0f64; n];
    if c <= 0.0 {
        out[..n].copy_from_slice(&yhat[..n]);
        return out;
    }
    let mut wts = vec![0.0f64; n];
    for i in 0..n {
        let t = 1.0 - (y[i] - yhat[i]) * (y[i] - yhat[i]) * pwgts[i] / c;
        wts[i] = t * rwgts[i].sqrt();
    }
    let sum: f64 = {
        // the Fortran reverse-order accumulation exactly
        let mut acc = 0.0;
        for i in (0..n).rev() {
            acc += wts[i];
        }
        acc
    };
    let cnorm = if sum != 0.0 { n as f64 / sum } else { 0.0 };
    for i in 0..n {
        out[i] = yhat[i] + (cnorm * rwgts[i]) * (y[i] - yhat[i]);
    }
    out
}

/// ehg141 — the approximate delta statistics exactly as the Fortran's
/// coefficient-table evaluation arranges: corx and z from the trace ratio,
/// the interpolation constants selected by dimension and degree, delta1
/// and delta2 from the exponentiated forms.
pub fn ehg141(
    trl: f64,
    n: usize,
    deg: usize,
    k: usize,
    d: usize,
    _nsing: usize,
) -> (f64, f64, usize) {
    let c: [f64; 48] = [
        0.2971620, 0.3802660, 0.5886043, 0.4263766, 0.3346498, 0.6271053, 0.5241198, 0.3484836,
        0.6687687, 0.6338795, 0.4076457, 0.7207693, 0.1611761, 0.3091323, 0.4401023, 0.2939609,
        0.3580278, 0.5555741, 0.3972390, 0.4171278, 0.6293196, 0.4675173, 0.4699070, 0.6674802,
        0.2848308, 0.2254512, 0.2914126, 0.5393624, 0.2517230, 0.3898970, 0.7603231, 0.2969113,
        0.4740130, 0.9664956, 0.3629838, 0.5348889, 0.2075670, 0.2822574, 0.2369957, 0.3911566,
        0.2981154, 0.3623232, 0.5508869, 0.3501989, 0.4371032, 0.7002667, 0.4291632, 0.4930370,
    ];
    let dk = match deg {
        0 => 1,
        1 => d + 1,
        _ => ((d + 2) * (d + 1)) / 2,
    };
    let corx = (k as f64 / n as f64).sqrt();
    let z0 = ((k as f64 / trl).sqrt() - corx) / (1.0 - corx);
    let z = z0.clamp(0.0, 1.0);
    // ehg176 — the exponent interpolation exactly: the reference evaluates
    // the cubic spline of z; the table here follows the Fortran data.
    let c4 = {
        // ehg176 port: the piecewise polynomial coefficients exactly as the
        // netlib reference arranges them.
        ehg176_exact(z)
    };
    let c4 = c4.exp();
    let mut i = 1 + 3 * ((d.min(4)) - 1 + 4 * (deg - 1));
    let (c1, c2, c3) = if d <= 4 {
        (c[i - 1], c[i], c[i + 1])
    } else {
        (
            c[i - 1] + (d as f64 - 4.0) * (c[i - 1] - c[i - 4]),
            c[i] + (d as f64 - 4.0) * (c[i] - c[i - 3]),
            c[i + 1] + (d as f64 - 4.0) * (c[i + 1] - c[i - 2]),
        )
    };
    let delta1 = n as f64 - trl * (c1 * z.powf(c2) * (1.0 - z).powf(c3) * c4).exp();
    i += 24;
    let (c1, c2, c3) = if d <= 4 {
        (c[i - 1], c[i], c[i + 1])
    } else {
        (
            c[i - 1] + (d as f64 - 4.0) * (c[i - 1] - c[i - 4]),
            c[i] + (d as f64 - 4.0) * (c[i] - c[i - 3]),
            c[i + 1] + (d as f64 - 4.0) * (c[i + 1] - c[i - 2]),
        )
    };
    let delta2 = n as f64 - trl * (c1 * z.powf(c2) * (1.0 - z).powf(c3) * c4).exp();
    (delta1, delta2, dk)
}

/// ehg176 — the exact port of the exponent interpolation: the fixed
/// tabulated tessellation evaluated through the Hermite blending exactly as
/// the netlib reference arranges, the tree structure baked from the Fortran
/// data statements.
fn ehg176_exact(z: f64) -> f64 {
    const A: [i64; 18] = [0, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0];
    const XI: [f64; 18] = [
        0.0, 0.3705, 0.2017, 0.5591, 0.1204, 0.2815, 0.4536, 0.7132, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
        0.0, 0.8751, 0.0, 0.0,
    ];
    const LO: [i64; 18] = [0, 2, 4, 6, 8, 10, 12, 14, 0, 0, 0, 0, 0, 0, 0, 16, 0, 0];
    const HI: [i64; 18] = [0, 3, 5, 7, 9, 11, 13, 15, 0, 0, 0, 0, 0, 0, 0, 17, 0, 0];
    const C1: [i64; 18] = [0, 1, 1, 3, 1, 4, 3, 5, 1, 6, 4, 7, 3, 8, 5, 9, 9, 10];
    const C2: [i64; 18] = [0, 2, 3, 2, 4, 3, 5, 2, 6, 4, 7, 3, 8, 5, 9, 2, 10, 2];
    const VERT: [f64; 11] = [
        0.0, -0.005, 1.005, 0.3705, 0.2017, 0.5591, 0.1204, 0.2815, 0.4536, 0.7132, 0.8751,
    ];
    const VV0: [f64; 11] = [
        0.0, -0.090572, -0.010856, -0.053718, 0.026152, -0.058387, 0.095807, -0.031926, -0.06417,
        -0.020636, 0.040172,
    ];
    const VV1: [f64; 11] = [
        0.0, 4.4844, -0.7736, -0.3495, -0.7286, 0.1611, -0.7978, -0.4457, 0.032813, 0.335,
        -0.041032,
    ];
    // descend exactly as ehg128 arranges the walk
    let mut j = 1usize;
    while A[j] != 0 {
        j = if z <= XI[j] {
            LO[j] as usize
        } else {
            HI[j] as usize
        };
    }
    let lo_v = C1[j] as usize;
    let hi_v = C2[j] as usize;
    let vlo = VERT[lo_v];
    let vhi = VERT[hi_v];
    let h = (z - vlo) / (vhi - vlo);
    let phi0 = (1.0 - h).powi(2) * (1.0 + 2.0 * h);
    let phi1 = h.powi(2) * (3.0 - 2.0 * h);
    let psi0 = h * (1.0 - h).powi(2);
    let psi1 = h.powi(2) * (h - 1.0);
    phi0 * VV0[lo_v] + phi1 * VV0[hi_v] + (psi0 * VV1[lo_v] + psi1 * VV1[hi_v]) * (vhi - vlo)
}

/// lowesa — the degree-blended delta statistics exactly as the Fortran
/// arranges: interpolation between the degree-one and degree-two estimates
/// by the tau position.
pub fn lowesa(trl: f64, n: usize, d: usize, tau: usize, nsing: usize) -> (f64, f64) {
    let (d1a, d2a, dka) = ehg141(trl, n, 1, tau, d, nsing);
    let (d1b, d2b, dkb) = ehg141(trl, n, 2, tau, d, nsing);
    if dkb == dka {
        return (d1a, d2a);
    }
    let alpha = (tau as f64 - dka as f64) / (dkb as f64 - dka as f64);
    (
        (1.0 - alpha) * d1a + alpha * d1b,
        (1.0 - alpha) * d2a + alpha * d2b,
    )
}

#[cfg(test)]
mod tests {
    use super::{FitWork, direct_fit, ehg126, interpolate, loess_fit_exact};

    #[test]
    fn leverage_prefix_matches_full_dqrsl_bit_for_bit() {
        // Exercise short and square fits, both sides of the native dot
        // product block size, and a zero weight at the edge of each window.
        for (n, k) in [(3, 3), (8, 1), (31, 2), (32, 3), (67, 3), (750, 3)] {
            let x: Vec<_> = (0..n).map(|i| (i as f64 + 0.25) / n as f64).collect();
            let mut psi: Vec<_> = (0..=n).collect();
            let weights = vec![1.0; n + 1];
            let degree = k as i64 - 1;
            let fit = super::ehg127(
                &[0.1],
                n,
                1,
                n,
                1.0,
                &x,
                &mut psi,
                &weights,
                &weights,
                k,
                1,
                degree,
                &[degree],
            );
            let qr = fit.b.clone();
            let mut leverage = super::Leverage::new(fit, k);
            for p in 1..=n {
                let mut reference = vec![0.0; n];
                reference[p - 1] = leverage.fit.w[p];
                crate::linpack::dqrsl_qty(&qr, n, n, k, &leverage.fit.qraux, &mut reference);
                leverage.project(p);
                for (value, expected) in leverage.eta.iter().zip(&reference).take(k) {
                    assert_eq!(value.to_bits(), expected.to_bits(), "n={n} k={k} p={p}");
                }
            }
        }
    }

    #[test]
    fn ehg126_uses_nvmax_stride_and_bit_reversed_corners() {
        let d = 2usize;
        let n = 3usize;
        let vc = 4usize;
        let nvmax = 5usize;
        // x is n×d column-major: first coordinates 1,3,5; second 10,20,30.
        let x = vec![1.0, 3.0, 5.0, 10.0, 20.0, 30.0];
        let mut v = vec![0.0f64; nvmax * d];
        ehg126(d, n, vc, &x, &mut v, nvmax);
        let at = |i: usize, k: usize| (i - 1) + (k - 1) * nvmax;
        assert_eq!(v[at(1, 1)], 0.98);
        assert_eq!(v[at(4, 1)], 5.02);
        assert_eq!(v[at(1, 2)], 9.9);
        assert_eq!(v[at(4, 2)], 30.1);
        // The interior vertices are the two remaining cube corners, copied
        // in the Fortran bit-reversal order rather than packed contiguously.
        assert_eq!(v[at(2, 1)], v[at(4, 1)]);
        assert_eq!(v[at(2, 2)], v[at(1, 2)]);
        assert_eq!(v[at(3, 1)], v[at(1, 1)]);
        assert_eq!(v[at(3, 2)], v[at(4, 2)]);
    }

    #[test]
    fn interpolate_diagonal_matches_gnu_leverage_oracle() {
        // GNU native-kernel oracle: n=8, x=seq(-1,1,length.out=8),
        // y=sin(seq_len(n)*0.3), weights=seq(0.5,1.5,length.out=8),
        // span=0.9, degree=1, direct native cell=0.18.
        let xs = vec![
            -1.0,
            -0.7142857142857143,
            -0.4285714285714286,
            -0.1428571428571429,
            0.1428571428571428,
            0.4285714285714284,
            0.7142857142857142,
            1.0,
        ];
        let ys = vec![
            0.29552020666133955,
            0.5646424733950354,
            0.7833269096274833,
            0.9320390859672263,
            0.9974949866040544,
            0.9738476308781953,
            0.8632093666488737,
            0.6754631805511511,
        ];
        let weights = vec![
            0.5,
            0.6428571428571428,
            0.7857142857142857,
            0.9285714285714286,
            1.0714285714285714,
            1.2142857142857142,
            1.3571428571428572,
            1.5,
        ];
        let expected = [
            0.5312969671113336,
            0.3298617207791244,
            0.2467699090006444,
            0.2963314052884357,
            0.29398421927720775,
            0.23014211555115388,
            0.2980706144930788,
            0.6748288836227263,
        ];
        let state = loess_fit_exact(&xs, &ys, &weights, 0.9, 1, 0.18);
        for work in [FitWork::Diagonal, FitWork::Surface] {
            let reduced = interpolate(&xs, (xs.len(), 1), &ys, &weights, (0.9, 1, 0.18), work);
            assert_eq!(reduced.fitted, state.fitted);
            assert_eq!(reduced.vval, state.vval);
            if work == FitWork::Diagonal {
                assert_eq!(reduced.diagonal, state.diagonal);
            }
            assert!(reduced.lmat.is_empty() && reduced.lf.is_empty() && reduced.lq.is_empty());
        }
        assert_eq!(state.diagonal.len(), expected.len());
        for (actual, oracle) in state.diagonal.iter().zip(expected.iter()) {
            assert!(
                (actual - oracle).abs() < 1e-12,
                "actual={actual:?} oracle={oracle:?}"
            );
        }
    }

    #[test]
    fn direct_own_point_leverage_matches_gnu_oracle() {
        let xs = vec![
            -1.0,
            -0.7142857142857143,
            -0.4285714285714286,
            -0.1428571428571429,
            0.1428571428571428,
            0.4285714285714284,
            0.7142857142857142,
            1.0,
        ];
        let ys = vec![
            0.29552020666133955,
            0.5646424733950354,
            0.7833269096274833,
            0.9320390859672263,
            0.9974949866040544,
            0.9738476308781953,
            0.8632093666488737,
            0.6754631805511511,
        ];
        let weights = vec![
            0.5,
            0.6428571428571428,
            0.7857142857142857,
            0.9285714285714286,
            1.0714285714285714,
            1.2142857142857142,
            1.3571428571428572,
            1.5,
        ];
        let expected = [
            0.5312969671113336,
            0.3298617207791245,
            0.2467699090006444,
            0.2963314052884357,
            0.29398421927720775,
            0.23014211555115383,
            0.2980706144930788,
            0.6740289428357363,
        ];
        let (_, rows) = direct_fit(&xs, &ys, &weights, 0.9, 1, &xs);
        for (i, oracle) in expected.iter().enumerate() {
            let actual = rows[i][i];
            assert!(
                (actual - oracle).abs() < 1e-12,
                "actual={actual:?} oracle={oracle:?}"
            );
        }
    }
}

#[cfg(test)]
mod lowesw_tests {
    use super::lowesw;

    #[test]
    fn bisquare_cutoffs_are_strict_and_preserve_tiny_scales() {
        // Median 1 and cmad 6 put both exact cutoffs in the sample.
        let r = [0.0, -0.006, 0.0061, 1.0, 1.0, 1.0, -5.994, 5.995, 10.0];
        let w = lowesw(&r);
        assert_eq!(&w[..2], &[1.0, 1.0]);
        assert!(w[2] < 1.0);
        assert!(w[6] > 0.0);
        assert_eq!(&w[7..], &[0.0, 0.0]);
        assert_eq!(lowesw(&[f64::from_bits(1); 3]), [1.0; 3]);
    }
}
