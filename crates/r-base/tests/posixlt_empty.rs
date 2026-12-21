#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn empty_strptime_round_trips_and_mutated_unbalanced_lt_errors_like_gnu() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"d0 <- strptime(as.Date(logical(0)), format='%Y-%m-%d', tz='GMT')
cat('len', length(d0), 'ulen', length(unclass(d0)), 'mday-before', length(d0$mday), '\n')
d0$mday <- 1
cat('after', length(d0), 'mday', length(d0$mday), '\n')
z <- tryCatch({ format(d0); 'no-error' }, error=function(e) conditionMessage(e))
cat('format', z, '\n')
empty.fmt <- tryCatch(strptime('2020-01-01', character(0), tz='GMT'), error=function(e) conditionMessage(e))
cat('empty-format', empty.fmt, '\n')
"#,
        )
        .expect("empty strptime probe");
    assert_eq!(
        output,
        concat!(
            "len 0 ulen 11 mday-before 0 \n",
            "after 1 mday 1 \n",
            "format zero-length component [[1]] in non-empty \"POSIXlt\" structure \n",
            "empty-format invalid 'format' argument \n",
        )
    );
}
