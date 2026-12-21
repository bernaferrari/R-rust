#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn explicit_row_names_determine_extent_without_columns() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        d <- data.frame(row.names=1:3)
        stopifnot(identical(dim(d),c(3L,0L)), identical(duplicated(d),c(FALSE,TRUE,TRUE)),
                  identical(anyDuplicated(d),0L), identical(row.names(unique(d)),"1"))
        d <- data.frame(row.names=c("one","two"))
        stopifnot(identical(row.names(d),c("one","two")))
        err <- function(x) tryCatch(data.frame(row.names=x),error=conditionMessage)
        stopifnot(identical(err(c("a","b","b","a")),"duplicate row.names: b, a"),
                  identical(err(c(NA_integer_,2L)),"row names contain missing values"))
    "#,
        )
        .unwrap();
}
