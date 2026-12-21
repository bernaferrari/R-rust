#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn data_frame_na_mask_respects_row_names_matrix_columns_and_column_dispatch() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
d <- data.frame(x=c(1,NA), b=c(FALSE,TRUE), c=I(matrix(c(1,NA,NA,4), 2)))
mask <- is.na(d)
stopifnot(identical(mask, is.na.data.frame(d)),
          identical(dim(mask), c(2L,4L)), identical(colnames(mask), c("x","b","","")),
          is.null(rownames(mask)),
          identical(as.vector(mask), c(FALSE,TRUE,FALSE,FALSE,FALSE,TRUE,TRUE,FALSE)))
rownames(d) <- c("u","v")
stopifnot(identical(rownames(is.na(d)), c("u","v")))
empty <- data.frame(row.names=c("a","b"))
stopifnot(identical(dim(is.na(empty)),c(2L,0L)),
          identical(rownames(is.na(empty)), c("a","b")))
is.na.reverse <- function(x) rev(is.na(unclass(x)))
d$x <- structure(c(1,NA),class="reverse")
stopifnot(identical(unname(is.na(d)[,1]), c(TRUE,FALSE)))
"#,
        )
        .unwrap();
}

#[test]
fn defunct_is_r_reports_the_original_call_and_condition_fields() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
e <- tryCatch(is.R(), error=identity)
stopifnot(identical(class(e), c("defunctError","error","condition")),
          identical(conditionCall(e), quote(is.R())), identical(e$old,"is.R"),
          is.null(e$new),is.null(e$package),
          identical(conditionMessage(e), "'is.R' is defunct.\nSee help(\"Defunct\")"))
gone <- function() .Defunct("new_name", package="sample")
e <- tryCatch(gone(),error=identity)
stopifnot(identical(e$new, "new_name"),identical(e$old,"gone"),
          identical(e$package,"sample"),identical(conditionCall(e),quote(gone())))
"#,
        )
        .unwrap();
}
