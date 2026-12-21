#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn lapack_pivoting_and_scaled_real_reflectors() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
x <- matrix(c(3,4,3,4), 2L)
dup <- qr(x,LAPACK=TRUE)
stopifnot(identical(dup$rank, 2L), identical(dup$pivot, 1:2),
          identical(dup$qraux,c(1.6,0)),
          identical(dup$qr,matrix(c(-5,.5,-5,0), 2L)),
          identical(qr(x)$rank,1L))
wide <- qr(matrix(c(3,4,4,-3,0,0), 2L),LAPACK=TRUE)
stopifnot(identical(wide$pivot,1:3),identical(wide$rank,2L),
          identical(wide$qraux,c(1.6,0)))
for (scale in c(1, 1e-300, 1e250)) {
    x <- matrix(1:4 * scale,2L)
    q <- qr(x,LAPACK=TRUE)
    stopifnot(identical(q$pivot, c(2L,1L)), all(is.finite(q$qr)),
              max(abs(qr.Q(q) %*% (qr.R(q) / scale) - x[, q$pivot] / scale)) < 1e-14)
}
stopifnot(identical(tryCatch(qr(matrix(numeric(),0L,4L),LAPACK=TRUE),error=conditionMessage),
                    "BLAS/LAPACK routine 'DGEQP3' gave error code -4"))
"#,
        )
        .unwrap();
}

// GNU R bac583951, reg-tests-1a.R PR#2867. The pivot places the
// alias last. Rounding in DLAQP2 determines its packed reflector.
#[cfg(any(
    all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"),
    all(target_os = "macos", target_arch = "aarch64")
))]
#[test]
fn aliased_column_matches_the_pinned_lapack_diagnostics() {
    let output = Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
set.seed(1)
X <- matrix(rnorm(40), 10L, 4L)
X[,1L] <- X[,2L]
q <- qr(X, LAPACK=TRUE)
stopifnot(identical(q$pivot,c(1L,3L,4L,2L)),identical(q$rank,4L))
cat(sprintf("%.6e", q$qr[,4L]), sep="\n")
cat(sprintf("%.6f", q$qraux[4L]), "\n", sep="")
"#,
        )
        .unwrap();
    let expected = if cfg!(target_os = "linux") {
        "-3.303634e+00
1.325190e-17
-5.000808e-18
5.367371e-17
-1.194452e-01
-1.431282e-02
1.978103e-02
5.480009e-01
3.116030e-01
8.595201e-06
1.416165
"
    } else {
        "-3.303634e+00
-7.503181e-19
4.484503e-16
5.849774e-16
5.456636e-02
9.156763e-02
8.283208e-02
-8.701514e-02
-2.710946e-01
-2.316848e-01
1.734658
"
    };
    assert_eq!(output, expected);
}
