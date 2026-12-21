#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn numeric_month_and_year_cut_steps_anchor_at_minimum_date() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"Dates <- seq(as.Date('2005/01/01'), as.Date('2009/01/01'), 'day')
show <- function(label, x) {
  cat(label, ' levels=', paste(levels(x), collapse='|'),
      ' table=', paste(as.vector(table(x)), collapse=','), '\n', sep='')
}
show('3 months', cut(Dates, '3 months'))
show('3 years', cut(Dates, '3 years'))
Dtimes <- as.POSIXlt(Dates)
show('posix 3 months', cut(Dtimes, '3 months'))
show('posix 3 years', cut(Dtimes, '3 years'))
"#,
        )
        .expect("stepped cut.Date probe");
    assert_eq!(
        output,
        concat!(
            "3 months levels=2005-01-01|2005-04-01|2005-07-01|2005-10-01|2006-01-01|2006-04-01|2006-07-01|2006-10-01|2007-01-01|2007-04-01|2007-07-01|2007-10-01|2008-01-01|2008-04-01|2008-07-01|2008-10-01|2009-01-01 table=90,91,92,92,90,91,92,92,90,91,92,92,91,91,92,92,1\n",
            "3 years levels=2005-01-01|2008-01-01 table=1095,367\n",
            "posix 3 months levels=2005-01-01|2005-04-01|2005-07-01|2005-10-01|2006-01-01|2006-04-01|2006-07-01|2006-10-01|2007-01-01|2007-04-01|2007-07-01|2007-10-01|2008-01-01|2008-04-01|2008-07-01|2008-10-01|2009-01-01 table=90,91,92,92,90,91,92,92,90,91,92,92,91,91,92,92,1\n",
            "posix 3 years levels=2005-01-01|2008-01-01 table=1095,367\n",
        )
    );
}
