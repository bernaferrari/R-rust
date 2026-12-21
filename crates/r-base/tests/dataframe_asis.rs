#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn asis_columns_keep_classes_formatting_and_gnu_names() {
    let mut session = Session::try_new().expect("initialize session");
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
    Session::try_new()
        .expect("initialize session")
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

#[test]
fn spliced_frames_supply_row_names_independently_of_asis_columns() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
desc <- structure(c("a", NA, "z"), names=c("A",NA,"Z"))
dd <- data.frame(desc=I(desc),row.names=c("A","M","Z"))
stopifnot(identical(data.frame(list(dd)), dd), identical(data.frame(dd),dd),
          identical(names(dd$desc), names(desc)),
          identical(tryCatch(data.frame(desc), error=conditionMessage),
                    "row names contain missing values"),
          identical(tryCatch(data.frame(I(desc)), error=conditionMessage),
                    "row names contain missing values"))
v <- setNames(1:3,c("X","Y","Z"))
auto <- data.frame(desc=I(desc),row.names=NULL)
stopifnot(identical(data.frame(list(auto)),auto),
          identical(row.names(data.frame(dd,v)),row.names(dd)),
          identical(row.names(data.frame(v,dd)),names(v)),
          identical(row.names(data.frame(list(dd,v))),row.names(dd)),
          identical(row.names(data.frame(list(v,dd))),names(v)),
          identical(row.names(data.frame(auto,v)),names(v)),
          identical(tryCatch(data.frame(dd,v,check.rows=TRUE),error=conditionMessage),
                    "mismatch of row names in arguments of 'data.frame', item 2"))
int <- structure(list(x=1:3),class="data.frame",row.names=2:4)
stopifnot(identical(attr(data.frame(int),"row.names"),2:4))
short <- setNames(1:2,letters[1:2])
msg <- origin <- NULL
r <- withCallingHandlers(data.frame(short,long=setNames(1:4,letters[1:4])),
    warning=function(w) {
        msg <<- conditionMessage(w)
        origin <<- conditionCall(w)[[1L]]
        invokeRestart("muffleWarning")
    })
stopifnot(identical(row.names(r),as.character(1:4)),
          identical(origin, quote(data.frame)),
          identical(msg,"row names were found from a short variable and have been discarded"))
"#,
        )
        .unwrap();
}
