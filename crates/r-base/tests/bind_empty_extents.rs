#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn bind_empty_extents() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
x <- matrix(0, 1, 0)
y <- matrix(0, 0, 1)
stopifnot(identical(cbind(x, integer()), x), identical(rbind(y, integer()), y))
stopifnot(identical(dim(cbind(matrix(0, 2, 0), character())), c(2L, 0L)),
          is.character(cbind(matrix(0, 2, 0), character())))
stopifnot(identical(cbind(matrix(1L, 2, 0), z=1:2), cbind(z=1:2)),
          identical(rbind(matrix(1L, 0, 2), z=1:2), rbind(z=1:2)))
z <- cbind(matrix(1, 0, 2), integer())
stopifnot(identical(dim(z), c(0L, 3L)), identical(dimnames(z), list(NULL, NULL)))
stopifnot(identical(dim(rbind(integer(), integer())), c(2L, 0L)))
msg <- tryCatch(cbind(matrix(1, 2, 0), integer(), matrix(0, 1, 1)), error=conditionMessage)
stopifnot(identical(msg, "number of rows of matrices must match (see arg 3)"))
"#,
        )
        .unwrap();
}
