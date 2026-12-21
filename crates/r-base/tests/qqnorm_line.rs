#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn normal_quantiles_preserve_positions_and_line_uses_distribution() {
    Session::try_new().expect("initialize session").eval_script(r##"
pdf(NULL)
msg <- tryCatch(qqline(I(1:12)),error=conditionMessage)
stopifnot(identical(msg, "plot.new has not been called yet"))
y <- c(3, 1, NA, 2)
q <- withVisible(qqnorm(y, plot.it=FALSE))
stopifnot(!q$visible, identical(q$value$y, y), identical(q$value$x, qnorm(ppoints(3))[c(3,1,NA,2)]),
          identical(qqnorm(y, plot.it=FALSE, datax=TRUE), list(x=y, y=q$value$x)),
          identical(tryCatch(qqnorm(NA_real_),error=conditionMessage), "y is empty or has only NAs"))
qqnorm.demo <- function(y, ...) "dispatched"
stopifnot(identical(qqnorm(structure(y,class="demo")), "dispatched"))
qqnorm(y)
counter <- 0L
qqline(I(1:12), distribution=function(p) {counter <<- counter+1L; p}, col="blue")
stopifnot(counter == 1L)
"##).unwrap();
}
