#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn as_data_frame_matrix_preserves_zero_column_row_extent_like_gnu() {
    let mut session = Session::try_new().expect("initialize session");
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

#[test]
fn implicit_matrix_class_uses_the_r_method_and_forces_input_once() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
m <- rbind(x=1:3,x=2:4,z=0)
count <- 0L
make_matrix <- function() {
    count <<- count + 1L
    invisible(gc())
    m
}
fixed <- as.data.frame(make_matrix())
stopifnot(identical(count,1L), identical(row.names(fixed), c("x","x.1","z")))
auto <- as.data.frame(m,make.names=NA)
stopifnot(identical(.row_names_info(auto,0L),.set_row_names(3L)))
err <- tryCatch(suppressWarnings(as.data.frame(m,make.names=FALSE)),error=conditionMessage)
stopifnot(identical(err,"duplicate 'row.names' are not allowed"))
x <- matrix(c("b","a"),2)
stopifnot(is.null(names(as.data.frame(x,optional=TRUE))),
          identical(row.names(as.data.frame(x,row.names=c("a","b"))),c("a","b")),
          is.factor(as.data.frame(x,stringsAsFactors=TRUE)[[1L]]))
"#,
        )
        .unwrap();
}
