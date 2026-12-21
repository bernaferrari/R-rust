#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn centering_mutates_the_input_and_preserves_attributes() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
x <- matrix(c(1,2,3,7),2,dimnames=list(c("a","b"),c("x","y")))
attr(x,"note") <- "matrix"
before <- attributes(x)
alias <- x
z <- .Call(stats:::C_DoubleCentre,x)
stopifnot(identical(x,z),identical(alias,z),identical(attributes(z),before),
          identical(as.vector(z),c(0.75,-0.75,-0.75,0.75)),
          identical(.Call(stats:::C_DoubleCentre,matrix(9,1,1)),matrix(0,1,1)),
          identical(.Call(stats:::C_DoubleCentre,matrix(numeric(),0,0)),matrix(numeric(),0,0)))
"#,
        )
        .unwrap();
}

#[test]
fn centering_uses_ordered_binary64_row_then_column_sums() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
m <- matrix(c(1e16,1,0.1,1,0.5,1e-8,-1e16,3,9),3)
z <- .Call(stats:::C_DoubleCentre,m)
stopifnot(identical(z[,1],c(6666666666666668,-3333333333333333,-3333333333333335.5)),
          identical(z[,2],c(2.0111111088888887,0.011111108888888888,-2.0222222177777782)))
d <- matrix(c(0,1,2,1,0,1,2,1,0),3,dimnames=list(letters[1:3],letters[1:3]))
fit <- cmdscale(d,k=1,x.ret=TRUE)
stopifnot(identical(d,as.matrix(as.dist(d))), identical(rownames(fit$points),letters[1:3]),
          identical(fit$x,.Call(stats:::C_DoubleCentre,d^2)))
"#,
        )
        .unwrap();
}

#[test]
fn centering_rejects_short_inputs_before_modifying_them() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
err <- function(x) tryCatch(x,error=conditionMessage)
stopifnot(identical(err(.Call(stats:::C_DoubleCentre,matrix(1:4,2))),
                    "REAL() can only be applied to a 'numeric', not a 'integer'"),
          identical(err(.Call(stats:::C_DoubleCentre)),
                    "Incorrect number of arguments (0), expecting 1 for 'DoubleCentre'"))
# Invalid dimensions must never cause out-of-range access in a direct call.
x <- matrix(as.double(1:6),3,2)
stopifnot(identical(err(.Call(stats:::C_DoubleCentre,x)),"invalid matrix dimensions"),
          identical(x,matrix(as.double(1:6),3,2)))
"#,
        )
        .unwrap();
}
