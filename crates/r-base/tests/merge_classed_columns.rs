#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn merge_preserves_non_key_column_classes_and_missing_rows() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
a <- data.frame(x = 1:4)
b <- data.frame(x = 1:3, y = factor(c("NA", "a", "b"), exclude = ""))
m <- merge(a, b, all.x = TRUE)
stopifnot(identical(m$y, b$y[c(1:3, NA_integer_)]), is.na(m[4,2]), !is.na(m[1,2]))
x <- data.frame(k=c(2L,1L), f=ordered(c("a","b"),levels=c("b","unused","a")))
y <- data.frame(k=c(2L,2L,3L), d=as.Date("2020-02-28")+0:2)
m <- merge(x, y, all=TRUE)
stopifnot(identical(m$f, x$f[c(2L,1L,1L,NA_integer_)]),
          identical(m$d, y$d[c(NA_integer_,1:3)]),
          identical(levels(x$f), c("b","unused","a")),
          identical(y$d, as.Date("2020-02-28")+0:2))
empty <- merge(x,y[3L,,drop=FALSE])
stopifnot(identical(empty$f,x$f[integer()]), identical(empty$d,y$d[integer()]))
"#,
        )
        .unwrap();
}

#[test]
fn merge_dispatches_column_subsets_and_protects_earlier_results() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
x <- data.frame(k=1:2, f=factor(c("a","b")))
y <- data.frame(k=1:2, payload=c(3L,4L))
class(y$payload) <- "tagged"
`[.tagged` <- function(x, i, ...) {
    invisible(gc())
    structure(unclass(x)[i], class="tagged")
}
out <- merge(x,y)
stopifnot(identical(out$payload, y$payload), identical(out$f, x$f))
`[.tagged` <- function(x,i,...) stop("failed while selecting rows")
stopifnot(identical(tryCatch(merge(x,y), error=conditionMessage), "failed while selecting rows"))
"#,
        )
        .unwrap();
}
