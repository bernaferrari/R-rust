#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn fft_preserves_gnu_na_payload_lattice() {
    let mut session = Session::new();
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
