#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn write_table_empty_columns() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
f <- tempfile()
d <- data.frame(row.names=c("first","second"))
write.csv(d, f)
stopifnot(identical(readLines(f), c('""', '"first",', '"second",')))
write.csv2(d, f)
stopifnot(identical(readLines(f), c('""', '"first";', '"second";')))
write.table(d, f, quote=FALSE, sep="::", col.names=FALSE)
stopifnot(identical(readLines(f), c("first::", "second::")))
write.table(d, f, row.names=FALSE, col.names=FALSE)
stopifnot(identical(readLines(f), c("", "")))
write.table(matrix(1,2,0), f, row.names=c("a","b"), sep="|", col.names=FALSE)
stopifnot(identical(readLines(f), c('"a"|', '"b"|')))
write.table(matrix(1:4,2), f, quote=FALSE, sep="|", col.names=FALSE)
stopifnot(identical(readLines(f), c("1|1|3", "2|2|4")))
unlink(f)
"##,
        )
        .unwrap();
}
