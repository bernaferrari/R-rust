#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn asis_columns_keep_classes_formatting_and_gnu_names() {
    let mut session = Session::new();
    let output = session
        .eval_script(
            r#"z <- rep(as.POSIXct('2020-01-02 03:04:05', tz='UTC'), 2)
cat('class I(z):', paste(class(I(z)), collapse='|'), '\n', sep='')
cat('format I(z):', paste(format(I(z)), collapse='|'), ' n=', paste(nchar(format(I(z))), collapse=','), '\n', sep='')
print(data.frame(I(z)))
shownames <- function(label, x) cat(label, ':', paste(names(x), collapse='|'), '\n', sep='')
m <- matrix(1:10, ncol=2)
mn <- m; colnames(mn) <- c('aa','bb')
shownames('plain', data.frame(z))
shownames('asis', data.frame(I(z)))
shownames('literal', data.frame(1:5))
shownames('matrix', data.frame(m))
shownames('asis-matrix', data.frame(I(m)))
shownames('named-matrix', data.frame(mn))
shownames('tagged-matrix', data.frame(a=m))
shownames('duplicate', data.frame(z, z))
shownames('empty-false', data.frame(1:5, fix.empty.names=FALSE))
shownames('check-false', data.frame(1:5, check.names=FALSE))
"#,
        )
        .expect("AsIs data-frame probe");
    assert_eq!(
        output,
        concat!(
            "class I(z):AsIs|POSIXct|POSIXt\n",
            "format I(z):2020-01-....|2020-01-.... n=12,12\n",
            "             z\n",
            "1 2020-01-....\n",
            "2 2020-01-....\n",
            "plain:z\n",
            "asis:z\n",
            "literal:X1.5\n",
            "matrix:X1|X2\n",
            "asis-matrix:m\n",
            "named-matrix:aa|bb\n",
            "tagged-matrix:a.1|a.2\n",
            "duplicate:z|z.1\n",
            "empty-false:\n",
            "check-false:1:5\n",
        )
    );
}

#[test]
fn as_is_preserves_column_labels_in_constructor_and_rbind() {
    Session::new()
        .eval_script(
            r#"
x <- setNames(1:10, letters[1:10])
df <- data.frame(x=I(x))
stopifnot(identical(names(df$x), names(x)),
          identical(rownames(df), names(x)),
          identical(names(as.data.frame(I(x))[[1L]]), names(x)),
          is.null(names(data.frame(x=x)$x)))
df2 <- rbind(df, df[7:8,,drop=FALSE])
stopifnot(identical(names(df2$x), c(names(x), names(x)[7:8])))
df$y <- I(x)
stopifnot(is.null(names(df$y)))
m <- matrix(1:10, 5, 2, dimnames=list(letters[1:5],c("i","ii")))
for (cl in c("AsIs","model.matrix")) {
    class(m) <- cl
    d <- data.frame(x=m)
    stopifnot(identical(names(d), "x"), identical(rownames(d), rownames(m)),
              identical(rownames(rbind(d,d)$x), rep(rownames(m), 2)))
}
"#,
        )
        .expect("as is preserves column labels in constructor and rbind");
}
