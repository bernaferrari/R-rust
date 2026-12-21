#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn bare_year_uses_target_calendar_policy_and_explicit_width_wins() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(r#"cat(format(as.POSIXlt(ISOdate(774,7,10)), "%Y %04Y"))"#)
        .unwrap();
    let expected = if cfg!(all(target_os = "linux", target_env = "gnu")) {
        "774 0774"
    } else {
        "0774 0774"
    };
    assert_eq!(output.trim(), expected);
}
