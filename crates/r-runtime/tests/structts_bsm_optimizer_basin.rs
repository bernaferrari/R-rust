use r_runtime::embed::PureSession;

/// Regression guard for the historical StructTS BSM optimizer-basin
/// divergence (rport-p58y5). The old multi-start implementation could leave
/// GNU's explicit `init = rep(1, 4) * vx` trajectory and land in a different
/// local optimum. The current R-level GNU implementation shares the same
/// landing basin on the seed probes recorded in the bead, the scaled and
/// transformed AirPassengers/UKgas variants, and the conformance BSM series.
///
/// The exact string intentionally uses four significant coefficient digits,
/// hundredths in the variance-normalized scale, and six fractional loglik
/// digits: the remaining L-BFGS-B compiler-contraction frontier can move
/// terminal bits, while this precision is still far tighter than the
/// historical basin separation.
#[test]
fn structts_bsm_explicit_init_stays_in_gnu_optimizer_basin() {
    let mut session = PureSession::try_new().expect("initialize session");
    let script = r#"probe_bsm <- function(label, x) {
    xv <- as.ts(x)
    dim(xv) <- NULL
    storage.mode(xv) <- "double"
    vx <- var(xv, na.rm = TRUE) / 100
    fit <- StructTS(x, type = "BSM", init = rep(1, 4) * vx)
    code <- if (!is.null(fit$code)) fit$code else fit$convergence
    cat(label,
        " freq=", frequency(x),
        " coef=", paste(sprintf("%.4g", as.numeric(fit$coef)), collapse = ","),
        " norm=", paste(sprintf("%.2f", as.numeric(fit$coef) / vx), collapse = ","),
        " loglik=", sprintf("%.6f", fit$loglik),
        " code=", code,
        "\n", sep = "")
}
for (seed in c(7, 42, 99)) {
    set.seed(seed)
    probe_bsm(paste0("seed", seed), ts(rnorm(60), frequency = 4))
}
probe_bsm("airpassengers-raw", AirPassengers)
probe_bsm("airpassengers-log10", log10(AirPassengers))
probe_bsm("airpassengers-log10minus2", log10(AirPassengers) - 2)
probe_bsm("airpassengers-log", log(AirPassengers))
probe_bsm("airpassengers-sqrt", sqrt(AirPassengers))
probe_bsm("ukgas-log10", log10(UKgas))
probe_bsm("ukgas-log", log(UKgas))
probe_bsm("corpus1016-first", ts(c(1, 3, 2, 4, 2, 5, 3, 6, 3, 6, 4, 8), frequency = 4))
probe_bsm("corpus1016-second", ts(rep(c(1, 2, 3, 2), 4), frequency = 4))
"#;

    let output = session.eval_output(script).unwrap();
    assert_eq!(
        output,
        "seed7 freq=4 coef=0.2757,0,0,0.6494 norm=28.42,0.00,0.00,66.94 loglik=-98.342870 code=0\n\
         seed42 freq=4 coef=0,0.0001971,0,1.258 norm=0.00,0.01,0.00,94.89 loglik=-103.494666 code=0\n\
         seed99 freq=4 coef=0.01099,0,0,0.8945 norm=1.17,0.00,0.00,95.16 loglik=-93.137684 code=0\n\
         airpassengers-raw freq=12 coef=0,161,29.85,0 norm=0.00,1.12,0.21,0.00 loglik=-663.991599 code=0\n\
         airpassengers-log10 freq=12 coef=0.0001456,0,0.0002635,0 norm=0.40,0.00,0.72,0.00 loglik=282.809681 code=0\n\
         airpassengers-log10minus2 freq=12 coef=0.0001456,0,0.0002635,0 norm=0.40,0.00,0.72,0.00 loglik=282.809681 code=0\n\
         airpassengers-log freq=12 coef=0.0007718,0,0.001397,0 norm=0.40,0.00,0.72,0.00 loglik=162.709009 code=0\n\
         airpassengers-sqrt freq=12 coef=0,0.1316,0.0221,0 norm=0.00,1.04,0.17,0.00 loglik=-148.906901 code=0\n\
         ukgas-log10 freq=4 coef=0,1.733e-05,0.0007137,0.0003678 norm=0.00,0.02,0.80,0.41 loglik=153.999297 code=0\n\
         ukgas-log freq=4 coef=0,9.188e-05,0.003784,0.00195 norm=0.00,0.02,0.80,0.41 loglik=63.923793 code=0\n\
         corpus1016-first freq=4 coef=0.01285,0,0.1416,0 norm=0.31,0.00,3.47,0.00 loglik=-17.511980 code=0\n\
         corpus1016-second freq=4 coef=0.02086,0.008134,0.02332,0 norm=3.91,1.53,4.37,0.00 loglik=-14.541736 code=0\n"
    );
}
