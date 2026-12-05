#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn as_data_frame_matrix_preserves_zero_column_row_extent_like_gnu() {
    let mut session = Session::new();
    session
        .eval_script(
            r#"x <- data.frame(a=1:3)
x30 <- x[, -1]
m30 <- as.matrix(x30)
z <- as.data.frame(m30)
stopifnot(identical(dim(z), c(3L, 0L)))
stopifnot(identical(row.names(z), c('1', '2', '3')))
stopifnot(identical(dim(as.data.frame(matrix(logical(0), 0, 0))), c(0L, 0L)))
"#,
        )
        .expect("as.data.frame.matrix zero-column row extent regression");
}
