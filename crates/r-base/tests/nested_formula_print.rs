#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn nested_formulas_use_registered_print_methods() {
    Session::try_new().expect("initialize session").eval_script(r##"
f <- y ~ x + x1
a <- capture.output(print(list(f)))
b <- capture.output(print.default(list(f)))
c <- capture.output(print(list(list(f))))
d <- capture.output(print.default(f))
stopifnot(identical(a,c("[[1]]","y ~ x + x1","")),
          identical(b,a), identical(c,c("[[1]]","[[1]][[1]]","y ~ x + x1","","")),
          any(grepl("Environment", d)))
print.mydemo <- function(x, ...) {gc();cat("custom\n")}
stopifnot(identical(capture.output(print(list(lhs=structure(1L,class="mydemo")))), c("$lhs","custom","")))
"##).unwrap();
}
