#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn simulated_pearson_report_wraps_method_and_statistics_independently() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
invisible(Sys.setlocale("LC_CTYPE", "C"))
stopifnot(!l10n_info()[["MBCS"]])
stopifnot(identical(nchar(c("\t", "x\ty", "\n"), "width"), c(1L, 3L, 1L)))
set.seed(28)
rc <- c(63194L, 4787074L)
cc <- c(34677L, 4815591L)
R2 <- simplify2array(r2dtable(1000, rc, cc))
z <- chisq.test(R2[,,1], simulate.p.value = TRUE)
before <- z$method
options(width=99)
stopifnot(identical(capture.output(print(z)), c("",
    "\tPearson's Chi-squared test with simulated p-value (based on 2000 replicates)",
    "", "data:  R2[, , 1]", "X-squared = 0.0032221, df = NA, p-value = 0.964", "")))
options(width=30)
stopifnot(identical(capture.output(print(z)), c("",
    "\tPearson's Chi-squared", "\ttest with simulated", "\tp-value (based on 2000",
    "\treplicates)", "", "data:  R2[, , 1]", "X-squared = 0.0032221, df",
    "= NA, p-value = 0.964", "")))
options(width=36)
stopifnot(identical(capture.output(print(z, prefix="+ ")), c("",
    "+ Pearson's Chi-squared test", "+ with simulated p-value (based",
    "+ on 2000 replicates)", "", "data:  R2[, , 1]", "X-squared = 0.0032221, df = NA,",
    "p-value = 0.964", "")), identical(z$method, before))
"##,
        )
        .unwrap();
}
