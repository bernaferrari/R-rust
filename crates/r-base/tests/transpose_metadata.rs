#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn transpose_keeps_non_shape_attributes_and_reverses_margin_labels() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
x <- structure(matrix(1:6, 2L), tokens=letters[1:3], text="custom")
y <- t(x)
stopifnot(identical(dim(y), c(3L,2L)), identical(attr(y,"tokens"), letters[1:3]),
          identical(attr(y,"text"), "custom"), is.null(names(y)))
dimnames(x) <- list(rows=c("r","s"), cols=c("a","b","c"))
y <- t(x)
stopifnot(identical(dimnames(y),rev(dimnames(x))),
          identical(attr(y,"tokens"),letters[1:3]),identical(attr(y,"text"),"custom"))
 "#,
        )
        .unwrap();
}
