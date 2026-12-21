#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn tukeyline_preserves_call_and_original_order_while_polishing() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
x <- c(8,1,3,5,2,3,6)
y <- c(7,-5,13,15,3,5,99)
direct <- .Call(stats:::C_tukeyline,x,y,4L,quote(line(x,y,iter=4)))
z <- line(x,y,iter=4)
stopifnot(identical(names(z),c("call","coefficients","residuals","fitted.values")),
          identical(z$call,quote(line(x,y,iter=4))),identical(unclass(z),direct),
          identical(round(coef(z),8),c(-6.85339442,4.37067888)),
          identical(y-fitted(z),residuals(z)),
          identical(coef(line(x,y,0)),c(7,0)),
          identical(coef(line(x,y,NA_integer_)),c(7,0)),
          identical(coef(line(cbind(x,y))),coef(line(x,y))))
"#,
        )
        .unwrap();
}

#[test]
fn line_handles_ties_incomplete_pairs_and_two_point_fits() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
x <- c(1,1,1,2,2,2)
y <- 1:6
stopifnot(identical(coef(line(x,y)),c(-1,3)),
          identical(coef(line(c(1,NA,3,4),c(NA,2,5,1))),c(17,-4)),
          all(is.nan(coef(line(c(2,2,2),c(1,2,4))))))
for (n in 2:50) {
    x <- rev(seq_len(n))
    stopifnot(identical(coef(line(x,1-2*x)),c(1,-2)))
}
"#,
        )
        .unwrap();
}

#[test]
fn line_validates_input_before_building_the_groups() {
    Session::try_new().expect("initialize session").eval_script(r#"
err <- function(x) tryCatch(x,error=conditionMessage)
stopifnot(identical(err(line(c(1,NA),c(2,4))),"insufficient observations"),
          identical(err(line(1:3,1:4)),"'x' and 'y' lengths differ"),
          identical(err(.Call(stats:::C_tukeyline,1:3,1:3,1L,NULL)),
                    "REAL() can only be applied to a 'numeric', not a 'integer'"),
          identical(err(.Call(stats:::C_tukeyline,c(1,2),c(1,2),1L)),
                    "Incorrect number of arguments (3), expecting 4 for 'tukeyline'"))
# A direct call must not read a short response or an empty group.
stopifnot(identical(err(.Call(stats:::C_tukeyline,c(1,2),1,1L,NULL)),"'x' and 'y' lengths differ"),
          identical(err(.Call(stats:::C_tukeyline,c(NA_real_,NA_real_),c(1,2),1L,NULL)),"insufficient observations"))
"#).unwrap();
}
