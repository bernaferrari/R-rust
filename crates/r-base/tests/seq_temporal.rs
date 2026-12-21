#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn seq_converts_posixlt_endpoints_before_calendar_stepping() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"show <- function(label, x) {
  cat(label, ' len=', length(x), ' class=', paste(class(x), collapse='|'),
      ' firstlast=', paste(as.numeric(c(head(x, 1), tail(x, 1))), collapse='|'), '\n', sep='')
}
start <- as.POSIXlt(as.Date('2005-01-01'))
show('lt months', seq(start, as.POSIXlt(as.Date('2005-06-01')), 'months'))
show('lt 3 months', seq(start, as.POSIXlt(as.Date('2005-06-01')), '3 months'))
show('lt years', seq(start, as.POSIXlt(as.Date('2007-01-01')), 'years'))
show('lt days', seq(start, as.POSIXlt(as.Date('2005-01-05')), 'days'))
"#,
        )
        .expect("POSIXlt seq probe");
    assert_eq!(
        output,
        concat!(
            "lt months len=6 class=POSIXct|POSIXt firstlast=1104537600|1117584000\n",
            "lt 3 months len=2 class=POSIXct|POSIXt firstlast=1104537600|1112313600\n",
            "lt years len=3 class=POSIXct|POSIXt firstlast=1104537600|1167609600\n",
            "lt days len=5 class=POSIXct|POSIXt firstlast=1104537600|1104883200\n",
        )
    );
}

#[test]
fn seq_compiled_caller_forwards_missing_end_promise() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"
seq_wrap <- compiler::cmpfun(function(beg, end, by, length.out = NULL) {
  seq(beg, end, by = by, length.out = length.out)
})
cat("num=", paste(seq_wrap(1, by = 2, length.out = 4), collapse = ","), "\n", sep = "")
t0 <- as.POSIXct("2000-01-01 00:00:00", tz = "UTC")
pt <- seq_wrap(t0, by = "1 day", length.out = 3)
cat("posix=", length(pt), "|", paste(as.numeric(pt), collapse = ","), "\n", sep = "")
"#,
        )
        .expect("compiled seq caller forwarding missing end");
    assert_eq!(
        output,
        "num=1,3,5,7\nposix=3|946684800,946771200,946857600\n"
    );
}
