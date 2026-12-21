#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn fft_preserves_gnu_na_payload_lattice() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
z <- fft(c(1, NA, 3))
stopifnot(identical(capture.output(print(z)), "[1] NA NA NA"))
stopifnot(identical(is.nan(z), c(FALSE, FALSE, FALSE)))
stopifnot(identical(is.na(z), c(TRUE, TRUE, TRUE)))
znan <- fft(c(1, NaN, 3))
stopifnot(identical(is.nan(znan), c(TRUE, TRUE, TRUE)))
mixed <- fft(complex(real=c(1, NA, 3), imaginary=c(0, NaN, 0)))
stopifnot(identical(is.nan(mixed), c(TRUE, TRUE, TRUE)))
stopifnot(identical(capture.output(print(mixed)), "[1] NA NA NA"))
zi <- fft(complex(real=c(1, 0, 3), imaginary=c(0, NA, 0)))
stopifnot(identical(is.nan(zi), c(FALSE, FALSE, FALSE)))
stopifnot(identical(capture.output(print(zi)), "[1] NA NA NA"))
m <- matrix(c(1, NA, 3, 4, 5, 6), nrow=2)
stopifnot(identical(capture.output(print(fft(m))), c(
"     [,1] [,2] [,3]",
"[1,]   NA   NA   NA",
"[2,]   NA   NA   NA"
)))
mv <- mvfft(m)
stopifnot(identical(as.vector(is.na(mv)), c(TRUE, TRUE, rep(FALSE, 4))))
cat("ok\n")
"#;
    let output = session.eval_script(script).expect("fft NA lattice probe");
    assert_eq!(output, "ok\n");
}

#[test]
fn smoothed_periodogram_uses_padded_length_and_modified_daniell_kernel() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
pAR <- c(2.7607, -3.82, 2.6535, -0.9238)
N <- 1 + 2^14# 16385
set.seed(123)
x <- arima.sim(model = list(ar = pAR), n = N)
spP <- spec.pgram(x, spans = 41, plot=FALSE)
spA <- spec.ar(x=list(ar=pAR, order=4, var.pred=1, frequency=1),
               n.freq = spP$n.used %/% 2, plot=FALSE)
r <- spP$spec / spA$spec
stopifnot(abs(mean(r) - 1) < 0.003)
stopifnot(spP$n.used == 16875, spP$orig.n == N,
          length(spP$spec) == 8437, length(spP$spec) == length(spA$spec),
          identical(spP$method, "Smoothed Periodogram"),
          max(abs(spP$spec[1:3] - c(6.846740, 6.630683, 6.099839))) < 1e-6)
k <- kernel("modified.daniell", 2)
stopifnot(identical(k$coef, c(0.25,0.25,0.125)))
z <- cbind(a = sin(1:16), b = cos(1:16))
p <- spec.pgram(z, spans = 5, plot = FALSE)
stopifnot(identical(dim(p$spec), c(8L, 2L)), identical(dim(p$coh), c(8L, 1L)),
          identical(dim(p$phase), c(8L, 1L)), all(p$coh >= 0), all(p$coh <= 1))
"#,
        )
        .expect("smoothed periodogram uses padded length and modified daniell kernel");
}
