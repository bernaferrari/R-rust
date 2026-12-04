#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn seq_converts_posixlt_endpoints_before_calendar_stepping() {
    let mut session = Session::new();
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
