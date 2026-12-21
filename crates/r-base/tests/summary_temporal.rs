#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn min_max_and_difftime_sum_keep_temporal_attributes() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"show <- function(label, x) {
  cat(label, ': class=', paste(class(x), collapse='|'), ' type=', typeof(x),
      ' val=', paste(as.numeric(x), collapse='|'), ' tz=', paste(attr(x, 'tzone'), collapse='|'),
      ' units=', paste(attr(x, 'units'), collapse='|'), '\n', sep='')
}
d <- as.Date(c('2005-01-03', '2005-01-01', '2005-01-02'))
show('minDate', min(d))
show('maxDate', max(d))
show('minDateNA', min(c(d, as.Date(NA)), na.rm=TRUE))
ct <- as.POSIXct(c('2005-01-03 01:02:03', '2005-01-01 01:02:03'), tz='UTC')
show('minct', min(ct))
show('maxct', max(ct))
dt <- as.difftime(c(2, 3), units='hours')
show('mindiff', min(dt))
show('maxdiff', max(dt))
show('sumdiff', sum(dt))
show('summixeddiff', sum(as.difftime(1, units='hours'), as.difftime(30, units='mins')))
for (label in c('sumDate', 'prodDate', 'sumct', 'prodct', 'proddiff')) {
  z <- tryCatch(switch(label,
    sumDate=sum(d), prodDate=prod(d), sumct=sum(ct), prodct=prod(ct), proddiff=prod(dt)),
    error=function(e) e)
  cat(label, ': ', if (inherits(z, 'error')) paste('ERROR', conditionMessage(z)) else z, '\n', sep='')
}
"#,
        )
        .expect("temporal summary probe");
    assert_eq!(
        output,
        concat!(
            "minDate: class=Date type=double val=12784 tz= units=\n",
            "maxDate: class=Date type=double val=12786 tz= units=\n",
            "minDateNA: class=Date type=double val=12784 tz= units=\n",
            "minct: class=POSIXct|POSIXt type=double val=1104541323 tz=UTC units=\n",
            "maxct: class=POSIXct|POSIXt type=double val=1104714123 tz=UTC units=\n",
            "mindiff: class=difftime type=double val=2 tz= units=hours\n",
            "maxdiff: class=difftime type=double val=3 tz= units=hours\n",
            "sumdiff: class=difftime type=double val=5 tz= units=hours\n",
            "summixeddiff: class=difftime type=double val=5400 tz= units=secs\n",
            "sumDate: ERROR sum not defined for \"Date\" objects\n",
            "prodDate: ERROR prod not defined for \"Date\" objects\n",
            "sumct: ERROR 'sum' not defined for \"POSIXt\" objects\n",
            "prodct: ERROR 'prod' not defined for \"POSIXt\" objects\n",
            "proddiff: ERROR 'prod' not defined for \"difftime\" objects\n",
        )
    );
}

#[test]
fn posixlt_summary_converts_instants_and_counts_missing_values() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
t1 <- strptime(c("1930-08-06", "1925-11-03", "1959-03-28", NA,
                 sprintf("1960-02-%02d", 1:29)), format = "%Y-%m-%d", tz = "UTC")
s1 <- summary(t1)
stopifnot(identical(s1, summary(as.POSIXct(t1))), length(s1) == 6L,
          identical(attr(s1, "NAs"), 1L), length(format(as.Date(s1))) == 6L)
"#,
        )
        .expect("posixlt summary converts instants and counts missing values");
}
