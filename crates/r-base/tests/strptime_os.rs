#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn strptime_os_consumes_the_complete_strtod_seconds_token() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"Sys.setenv(TZ='UTC')
cat(is.na(strptime('100', '%OS3')$sec), is.na(strptime('999', '%OS3')$sec), '\n')
cat(strptime('12.123456789', '%OS3')$sec, strptime('12.9999999999', '%OS9')$sec, '\n')
cat(strptime('.2', '%OS')$sec, strptime('.', '%OS')$sec, strptime('x1', '%OS')$sec, '\n')
cat(strptime('60.999', '%OS')$sec, is.na(strptime('61', '%OS')$sec), is.na(strptime('1e2', '%OS')$sec), '\n')
z <- strptime('Inf', '%OS')
cat(is.na(z$sec), is.infinite(z$sec), z$isdst, '\n')
"#,
        )
        .expect("strptime %OS probe");
    assert_eq!(
        output,
        concat!(
            "TRUE TRUE \n",
            "12.12346 13 \n",
            "0.2 0 0 \n",
            "60.999 TRUE TRUE \n",
            "FALSE TRUE -1 \n",
        )
    );
}
