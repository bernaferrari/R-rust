//! Portable acceptance tests for the FMA-affected numerical paths.
//!
//! These check NUMERICAL PROPERTIES (monotonicity, round-trip identities,
//! orthogonality, convergence invariants), never decimal strings, so they
//! hold under both fused and unfused scalar arithmetic. They are the
//! executable form of docs/numerical-contracts.md: loose enough that 1-ulp
//! input differences (the only effect toggling FMA contraction has on these
//! quantities) pass, tight enough to catch real defects.
//!
//! Exact-oracle reproduction (bit-identical iterates, fn-evaluation counts)
//! is a separate, narrower contract owned by the conformance corpus and the
//! in-module golden tests; it is NOT re-asserted here.
//!
//! Surface notes: the beta kernels remain direct Rust entry points in
//! `r-math` and are exercised in place. The optimization and QR kernels
//! retired their raw-pointer FFI layer with the `appl` module; their living
//! equivalents are the R-level `optim(method = "BFGS")`, `qr()` and `lm()`
//! surfaces, so those contracts are exercised through `PureSession` exactly
//! as the embedders drive them. The retired kernel-only contracts that have
//! no living equivalent — vmmin's maxit=0 evaluation-count freeze and
//! dqrsl's in-place qty aliasing — are intentionally not re-asserted: they
//! pinned the deleted FFI plumbing, not numerical behavior.

use r_runtime::embed::PureSession;
use r_runtime::host::RValue;
use r_runtime::nmath::dist::beta::{dbeta_inner, pbeta_inner, qbeta_inner};

#[test]
fn real_vector_loops_preserve_signed_zero_attributes_and_missing_values() {
    let mut session = PureSession::try_new().expect("initialize session");
    let output = session
        .eval_output(include_str!("fixtures/real-vector-arithmetic.R"))
        .unwrap();
    assert_eq!(output, "ok\n");
}

#[test]
fn sum_preserves_sequence_values_and_gnu_missing_and_overflow_rules() {
    let mut session = PureSession::try_new().expect("initialize session");
    let output = session
        .eval_output(include_str!("fixtures/sum-sequence-contract.R"))
        .unwrap();
    assert_eq!(output, "ok\n");
}

// ===========================================================================
// qbeta / pbeta / dbeta: tail behavior, d/p/q identity, extremes, endpoints
// ===========================================================================

const SHAPE_CASES: &[(f64, f64)] = &[
    (1.0, 1.0),
    (2.0, 2.0),
    (0.5, 0.5),
    (2.0, 5.0),
    (5.0, 2.0),
    (3.0, 10.0),
    (100.0, 1.0),
    (1.0, 100.0),
    (0.05, 2.0),
    (1e6, 1e6),
];

/// p grid concentrated near the tails where FMA contraction changes the
/// rounding path the most.
fn p_grid() -> Vec<f64> {
    let mut ps: Vec<f64> = (1..=19).map(|i| i as f64 / 20.0).collect();
    for e in [3i32, 6, 9, 12] {
        let t = 10f64.powi(-e);
        ps.push(t);
        ps.push(1.0 - t);
    }
    ps.push(0.5);
    ps.sort_by(f64::total_cmp);
    ps
}

/// Round-trip tolerance derived from the conditioning: a perturbation dq of
/// the quantile perturbs pbeta(q) by about dbeta(q)*dq, and qbeta's own
/// accuracy in q is a few relative ulps plus the Newton convergence floor,
/// so |pbeta(qbeta(p)) - p| is bounded by ~1e-12 * (1 + q*density).
fn roundtrip_tol(q: f64, a: f64, b: f64) -> f64 {
    let density = dbeta_inner(q, a, b, false);
    1e-12 + (q * density).abs() * 1e-9
}

/// qbeta's documented accuracy is ~1e-8 relative for central p but degrades
/// in the deep tails (p < 1e-6); scale closed-form comparisons accordingly.
fn tail_rel(p: f64) -> f64 {
    if (1e-6..=1.0 - 1e-6).contains(&p) {
        1e-7
    } else {
        1e-3
    }
}

#[test]
fn qbeta_roundtrips_through_pbeta() {
    for &(a, b) in SHAPE_CASES {
        for &p in &p_grid() {
            let q = qbeta_inner(p, a, b, true, false);
            assert!(
                q.is_finite() && (0.0..=1.0).contains(&q),
                "q not in (0,1): p={p} a={a} b={b} q={q}"
            );
            let p1 = pbeta_inner(q, a, b, true, false);
            assert!(
                (p1 - p).abs() <= roundtrip_tol(q, a, b),
                "roundtrip: a={a} b={b} p={p} q={q} pbeta(q)={p1}"
            );
            // upper-tail / log-parametrized entry points must agree
            let p1u = pbeta_inner(q, a, b, false, false);
            assert!(
                (p1u - (1.0 - p)).abs() <= roundtrip_tol(q, a, b).max(1e-12),
                "upper tail: a={a} b={b} p={p} pbeta_upper={p1u}"
            );
        }
    }
}

#[test]
fn qbeta_log_p_entry_matches_plain_entry() {
    for &(a, b) in SHAPE_CASES {
        for &p in &p_grid() {
            let q_plain = qbeta_inner(p, a, b, true, false);
            let q_log = qbeta_inner(p.ln(), a, b, true, true);
            // log-space p loses a few ulp; the quantile inherits only that.
            assert!(
                (q_log - q_plain).abs() <= 1e-9 * q_plain.max(1e-300),
                "log.p: a={a} b={b} p={p} plain={q_plain} log={q_log}"
            );
            let lp = pbeta_inner(q_plain, a, b, true, true);
            // pbeta(log.p) represents p to high absolute accuracy on the
            // probability scale; the log magnifies rounding near p=1 by
            // 1/(1-p), so bound exp(lp) against p rather than lp against
            // ln p. The bound is relative so a wrong deep-tail log entry
            // (p=1e-12) cannot hide behind the absolute floor.
            assert!(
                (lp.exp() - p).abs() <= 1e-9 * p.max(1e-12),
                "pbeta log.p: a={a} b={b} p={p} log-pbeta={lp}"
            );
        }
    }
}

#[test]
fn qbeta_is_monotone_in_p_including_tails() {
    for &(a, b) in SHAPE_CASES {
        let ps = p_grid();
        for w in ps.windows(2) {
            let (p_lo, p_hi) = (w[0], w[1]);
            let q_lo = qbeta_inner(p_lo, a, b, true, false);
            let q_hi = qbeta_inner(p_hi, a, b, true, false);
            assert!(
                q_lo <= q_hi || (q_hi - q_lo).abs() < 1e-15,
                "lower.tail monotonicity broken: a={a} b={b} p={p_lo}->{p_hi} q={q_lo}->{q_hi}"
            );
            // upper-tail parametrization: larger p => smaller upper quantile
            let qu_lo = qbeta_inner(p_lo, a, b, false, false);
            let qu_hi = qbeta_inner(p_hi, a, b, false, false);
            assert!(
                qu_lo >= qu_hi || (qu_hi - qu_lo).abs() < 1e-15,
                "upper.tail monotonicity broken: a={a} b={b} p={p_lo}->{p_hi}"
            );
            // upper/lower + parameter-swap identity: for X ~ Beta(a,b),
            // q_upper^{a,b}(u) = 1 - q_lower^{b,a}(u).
            let q_u = qbeta_inner(p_lo, a, b, false, false);
            let q_inv = 1.0 - qbeta_inner(p_lo, b, a, true, false);
            assert!(
                (q_u - q_inv).abs() <= 1e-9,
                "upper-tail inversion: a={a} b={b} p={p_lo} q_u={q_u} 1-q_swap(p)={q_inv}"
            );
        }
    }
}

#[test]
fn qbeta_matches_closed_form_references() {
    // Independently justified closed forms, not oracle captures.
    for &p in &p_grid() {
        // Beta(1,1) is Uniform(0,1): qbeta(p) = p.
        let q = qbeta_inner(p, 1.0, 1.0, true, false);
        assert!((q - p).abs() <= 1e-12, "uniform: p={p} q={q}");
        // Beta(a,1) has CDF x^a, so qbeta(p) = p^(1/a).
        for &a in &[2.0, 0.5, 10.0] {
            let q = qbeta_inner(p, a, 1.0, true, false);
            let want = p.powf(1.0 / a);
            // qbeta's documented accuracy is ~1e-8 relative for central p
            // but degrades in the deep tails (p < 1e-6); bound accordingly.
            assert!(
                (q - want).abs() <= tail_rel(p) * want,
                "Beta(a,1): a={a} p={p} q={q} want={want}"
            );
        }
        // Beta(1,b) has CDF 1-(1-x)^b, so qbeta(p) = 1-(1-p)^(1/b).
        for &b in &[2.0, 0.5, 10.0] {
            let q = qbeta_inner(p, 1.0, b, true, false);
            let want = 1.0 - (1.0 - p).powf(1.0 / b);
            assert!(
                (q - want).abs() <= tail_rel(p) * want,
                "Beta(1,b): b={b} p={p} q={q} want={want}"
            );
        }
    }
    // Symmetric shapes have median exactly 1/2.
    for &a in &[2.0, 0.5, 7.5, 1e6] {
        let m = qbeta_inner(0.5, a, a, true, false);
        assert!((m - 0.5).abs() <= 1e-9, "symmetric median: a={a} m={m}");
    }
}

#[test]
fn qbeta_endpoint_and_extreme_parameter_behavior() {
    for &(a, b) in SHAPE_CASES {
        // CDF endpoints map to support endpoints.
        assert_eq!(qbeta_inner(0.0, a, b, true, false), 0.0);
        assert_eq!(qbeta_inner(1.0, a, b, true, false), 1.0);
        // log.p = TRUE accepts -Inf / 0 as p = 0 / 1.
        assert_eq!(qbeta_inner(f64::NEG_INFINITY, a, b, true, true), 0.0);
        assert_eq!(qbeta_inner(0.0, a, b, true, true), 1.0);
    }
    // p outside [0,1] is rejected with NaN (R_DOMAIN_ERROR path).
    assert!(qbeta_inner(-1e-3, 2.0, 2.0, true, false).is_nan());
    assert!(qbeta_inner(1.0 + 1e-3, 2.0, 2.0, true, false).is_nan());
    // Extreme but finite shapes stay inside the open support.
    for &(a, b) in &[(1e-3, 1e-3), (1e8, 1.0), (1.0, 1e8), (1e10, 1e10)] {
        for &p in &[1e-9, 0.5, 1.0 - 1e-9] {
            let q = qbeta_inner(p, a, b, true, false);
            assert!(
                q.is_finite() && (0.0..=1.0).contains(&q),
                "extreme shapes: a={a} b={b} p={p} q={q}"
            );
            assert!(
                (pbeta_inner(q, a, b, true, false) - p).abs() <= 1e-7,
                "extreme roundtrip: a={a} b={b} p={p}"
            );
        }
    }
}

#[test]
fn dbeta_is_the_derivative_of_pbeta() {
    // d/p identity by central differences on the log scale (keeps the
    // finite-difference error uniform across the support).
    for &(a, b) in &[(2.0, 5.0), (0.5, 0.5), (3.0, 3.0), (10.0, 1.5)] {
        for i in 1..10 {
            let x = i as f64 / 10.0;
            let h = 1e-6;
            let d_num = (pbeta_inner(x + h, a, b, true, false)
                - pbeta_inner(x - h, a, b, true, false))
                / (2.0 * h);
            let d = dbeta_inner(x, a, b, false);
            assert!(
                (d_num - d).abs() <= 1e-4 * d.max(1e-3),
                "d/p identity: a={a} b={b} x={x} analytic={d} numeric={d_num}"
            );
        }
    }
}

// ===========================================================================
// R-level scalar extraction helpers — the contracts below read numeric
// scalars back out of the session and assert tolerances in Rust, keeping
// the bounds independent of the printing surface.
// ===========================================================================

/// Evaluate `expr` in `session` and extract the scalar as f64, failing with
/// full context when the expression errors or is not a scalar.
fn scalar(session: &mut PureSession, expr: &str) -> f64 {
    let result = session.eval(expr);
    match result.typed {
        RValue::Real(Some(value)) => value,
        RValue::Integer(Some(value)) => f64::from(value),
        RValue::Logical(Some(value)) => f64::from(value as u8),
        other => {
            assert!(
                matches!(
                    other,
                    RValue::Real(Some(_)) | RValue::Integer(Some(_)) | RValue::Logical(Some(_))
                ),
                "scalar extraction failed for `{expr}`: {other:?} stderr {:?}",
                result.stderr
            );
            f64::NAN
        }
    }
}

/// Evaluate a multi-line setup script, failing with context on any error.
fn setup(session: &mut PureSession, script: &str) {
    let result = session.eval(script);
    assert!(
        !matches!(result.typed, RValue::Error(_)),
        "setup script errored: {:?}\nstderr: {:?}",
        result.typed,
        result.stderr
    );
}

// ===========================================================================
// optim BFGS (through the R-level surface): convergence code, decrease,
// gradient norm, optimum — the portable contract vmmin upheld, now driven
// through `optim(method = "BFGS")` exactly as user code reaches it.
// ===========================================================================

const ROSENBROCK_SETUP: &str = r#"
fr <- function(p) 100 * (p[2] - p[1]^2)^2 + (1 - p[1])^2
grr <- function(p) c(-400 * p[1] * (p[2] - p[1]^2) - 2 * (1 - p[1]), 200 * (p[2] - p[1]^2))
rb <- optim(c(-1.2, 1), fr, grr, method = "BFGS")
"#;

#[test]
fn bfgs_rosenbrock_satisfies_portable_convergence_contract() {
    let mut session = PureSession::try_new().expect("initialize session");
    setup(&mut session, ROSENBROCK_SETUP);

    // Convergence code: 0 = success, exactly as the C vmmin reported it.
    assert_eq!(
        scalar(&mut session, "rb$convergence"),
        0.0,
        "BFGS reported failure on Rosenbrock"
    );
    // Objective decrease from the (finite) start: rosenbrock(-1.2, 1) = 24.2.
    let fmin = scalar(&mut session, "rb$value");
    assert!(fmin < 24.2, "no decrease: f0=24.2 fmin={fmin}");
    // Statistical tolerance on the optimum (1,1) — the analytic minimum.
    let x_err = scalar(&mut session, "abs(rb$par[1] - 1)");
    let y_err = scalar(&mut session, "abs(rb$par[2] - 1)");
    assert!(x_err < 1e-4, "optimum x error: {x_err}");
    assert!(y_err < 1e-4, "optimum y error: {y_err}");
    assert!(fmin < 1e-10, "objective at optimum: {fmin}");
    // Gradient norm bound at the returned point, computed independently.
    let gnorm = scalar(&mut session, "sqrt(sum(grr(rb$par)^2))");
    assert!(gnorm < 1e-3, "gradient norm at result: {gnorm}");
}

#[test]
fn bfgs_quadratic_recovers_the_exact_minimum() {
    let mut session = PureSession::try_new().expect("initialize session");
    setup(
        &mut session,
        r#"
qf <- function(p) (p[1] - 3)^2 + 10 * (p[2] + 2)^2
qg <- function(p) c(2 * (p[1] - 3), 20 * (p[2] + 2))
qb <- optim(c(0, 0), qf, qg, method = "BFGS")
"#,
    );

    assert_eq!(scalar(&mut session, "qb$convergence"), 0.0);
    let x_err = scalar(&mut session, "abs(qb$par[1] - 3)");
    let y_err = scalar(&mut session, "abs(qb$par[2] + 2)");
    assert!(x_err < 1e-8, "x error: {x_err}");
    assert!(y_err < 1e-8, "y error: {y_err}");
    let fmin = scalar(&mut session, "qb$value");
    assert!(fmin < 1e-16, "fmin: {fmin}");
}

// ===========================================================================
// lm/qr (through the R-level surface): rank recovery, factorization
// structure, residual orthogonality, fitted values — the portable contract
// the LINPACK dqrdc2/dqrsl pair upheld, now driven through `qr()` and
// `lm()` exactly as user code reaches them.
// ===========================================================================

/// The deterministic noise-free design shared by the QR contract tests:
/// a ramp x1, an independent modular-permutation column x2, and linear
/// combinations of them — no RNG anywhere, so the contract pins only the
/// decomposition arithmetic.
const DESIGN_SETUP: &str = r#"
n <- 40L
x1 <- (0:(n - 1)) / n - 0.5
x2 <- ((0:(n - 1)) * 7 + 3) %% n / n - 0.4
ones <- rep(1, n)
"#;

#[test]
fn lm_qr_recovers_rank_on_known_rank_problems() {
    let mut session = PureSession::try_new().expect("initialize session");
    setup(&mut session, DESIGN_SETUP);
    // Full-rank design: x3 is an independent mixture of (x1, x2) — still
    // algebraically independent of them.
    setup(
        &mut session,
        r#"
x3 <- x1 * 0.3 - x2 * 1.1 + 0.05
xfull <- cbind(x1, x2, x3)
"#,
    );
    assert_eq!(
        scalar(&mut session, "qr(xfull)$rank"),
        3.0,
        "full-rank design misranked"
    );

    // Exactly collinear third column: rank must drop to 2.
    setup(
        &mut session,
        r#"
x3dep <- x1 + 2 * x2
xdep <- cbind(x1, x2, x3dep)
"#,
    );
    assert_eq!(
        scalar(&mut session, "qr(xdep)$rank"),
        2.0,
        "collinear design misranked"
    );
}

#[test]
fn qr_factorization_is_structured_and_reconstructs_the_input() {
    let mut session = PureSession::try_new().expect("initialize session");
    setup(&mut session, DESIGN_SETUP);
    setup(
        &mut session,
        r#"
x <- cbind(ones, x1, x2)
qrx <- qr(x)
qq <- qr.Q(qrx)
rr <- qr.R(qrx)
"#,
    );

    // Q is orthonormal: t(Q) %*% Q == I to rounding level.
    let qtq_err = scalar(&mut session, "max(abs(t(qq) %*% qq - diag(3)))");
    assert!(qtq_err <= 1e-12, "Q orthonormality broken: {qtq_err}");
    // R is upper triangular: nothing below the diagonal.
    let sub_tri = scalar(
        &mut session,
        "max(abs(rr[2, 1]), abs(rr[3, 1]), abs(rr[3, 2]))",
    );
    assert!(sub_tri <= 1e-14, "R not upper triangular: {sub_tri}");
    // Q %*% R reproduces the input columns in pivot order — the
    // decomposition contract the reflector arithmetic exists to satisfy.
    let recon_err = scalar(&mut session, "max(abs(qq %*% rr - x[, qrx$pivot]))");
    assert!(recon_err <= 1e-12, "QR reconstruction error: {recon_err}");
}

#[test]
fn lm_qr_residuals_are_orthogonal_to_the_column_space() {
    let mut session = PureSession::try_new().expect("initialize session");
    setup(&mut session, DESIGN_SETUP);
    // Out-of-span signal: the quadratic and interaction terms are not in
    // the column space of (1, x1, x2), so the residual is nonzero and the
    // orthogonality check has teeth — the invariant the reflector
    // arithmetic must not disturb at above-rounding level.
    setup(
        &mut session,
        r#"
y <- 2.0 - 1.5 * x1 + 0.75 * x2 + 0.3 * x1^2 + 0.2 * x1 * x2
fit <- lm(y ~ x1 + x2)
r <- resid(fit)
xb <- fitted(fit)
"#,
    );

    // Residuals must be nonzero (else orthogonality is vacuous) but
    // orthogonal to every column of the design at rounding level relative
    // to the scale of the computation.
    let r_scale = scalar(&mut session, "sqrt(sum(r^2))");
    assert!(r_scale > 1e-6, "residuals vacuously zero: {r_scale}");
    for (col, expr) in [
        ("ones", "abs(sum(r))"),
        ("x1", "abs(sum(r * x1))"),
        ("x2", "abs(sum(r * x2))"),
    ] {
        let xtr = scalar(&mut session, expr);
        assert!(
            xtr <= 1e-10 * r_scale * 40.0,
            "orthogonality broken: column {col} X'r={xtr} scale {r_scale}"
        );
    }
    // Fitted values decompose y exactly: xb + rsd == y.
    let decomp = scalar(&mut session, "max(abs(xb + r - y))");
    assert!(decomp <= 1e-12, "y decomposition broken: {decomp}");
}

#[test]
fn lm_qr_exact_system_has_machine_level_residual() {
    let mut session = PureSession::try_new().expect("initialize session");
    setup(&mut session, DESIGN_SETUP);
    // Consistent system: y lies exactly in the column space, so the
    // coefficients recover the truth and the residual is pure rounding —
    // bounded relative to ||y||, not a statistical bound.
    setup(
        &mut session,
        r#"
y <- 2.0 - 1.5 * x1 + 0.75 * x2
fit <- lm(y ~ x1 + x2)
"#,
    );

    let coef_err = scalar(&mut session, "max(abs(coef(fit) - c(2.0, -1.5, 0.75)))");
    assert!(coef_err <= 1e-10, "coefficient recovery: {coef_err}");
    let rel_resid = scalar(&mut session, "sqrt(sum(resid(fit)^2)) / sqrt(sum(y^2))");
    assert!(
        rel_resid <= 1e-12,
        "consistent system residual relative to ||y||: {rel_resid}"
    );
}
