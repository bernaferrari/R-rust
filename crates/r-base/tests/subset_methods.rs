#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn subset_and_with_dispatch_without_forcing_selection_expressions() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
d <- data.frame(a=1:4,b=c(1L,3L,NA,5L),c=letters[1:4])
s <- local({ threshold <- 1L; subset(d, b > threshold, select=c(c,a)) })
stopifnot(identical(s, d[c(2,4), c("c","a")]),
          identical(subset(d, b > 1, c, drop=TRUE), c("b","d")),
          identical(subset(d, select=-a), d[c("b","c")]),
          identical(subset(d[FALSE,], select=c(b,a)), d[FALSE,c("b","a")]),
          identical(tryCatch(subset(d,1:3),error=conditionMessage), "'subset' must be logical"),
          identical(subset(1:4,c(TRUE,NA,FALSE,TRUE)), c(1L,4L)))
m <- cbind(a=1:3,b=3:1)
stopifnot(identical(subset(m,c(TRUE,NA,FALSE), b, drop=TRUE), c(b=3L)),
          identical(subset(m,select=a), m[,1,drop=FALSE]))
subset.custom <- function(x, subset, ...) substitute(subset)
with.custom <- function(data, expr, ...) substitute(expr)
x <- structure(1L, class="custom")
stopifnot(identical(subset(x, stop("forced")), quote(stop("forced"))),
          identical(with(x, stop("forced")), quote(stop("forced"))),
          identical(with(expr=b,data=d), d$b))
"#,
        )
        .unwrap();
}
