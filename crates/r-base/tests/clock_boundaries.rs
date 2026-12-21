#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn strptime_checks_midnight_before_the_calendar_and_preserves_fractional_seconds() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
x <- strptime(c("2024-02-29 24:00:00","2023-12-31 24:00:00.125",
                "2023-02-30 24:00:00","2023-02-30 00:00:00",
                "2024-01-01 24:01:00","2024-01-01 24:00:01"),
              "%F %H:%M:%OS", tz="UTC")
stopifnot(identical(x$year[1:3], c(124L,124L,123L)),
          identical(x$mon[1:3], c(2L,0L,2L)),
          all(x$mday[1:3] == 1), all(x$hour[1:3] == 0),
          identical(x$sec[1:3],c(0,.125,0)),all(is.na(x$year[4:6])))
z <- strptime("2023-12-31 24:00:00 -0230","%F %T %z",tz="GMT")
stopifnot(z$year==124,z$mon==0,z$mday==1,z$hour==2,z$min==30)
"#,
        )
        .unwrap();
}

#[test]
fn strptime_preserves_local_leap_seconds_without_a_normalized_dst_hint() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
x <- strptime(c("2023-12-31 23:59:60","2024-02-29 24:00:00","2024-03-10 12:34:60"),
              "%F %T", tz="America/New_York")
stopifnot(identical(x$sec,c(60,0,60)),identical(x$wday,c(1L,5L,0L)),
          identical(x$yday,c(0L,60L,69L)),all(x$isdst== -1L),
          all(x$zone==""),all(is.na(x$gmtoff)))
"#,
        )
        .unwrap();
}
