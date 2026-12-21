#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn machine_long_double_agrees_with_numerical_precision() {
    let mut session = Session::try_new().expect("initialize session");
    let checks = if r_core::support::extended::USE_EXTENDED {
        "stopifnot(identical(.Machine$sizeof.longdouble,16L), identical(.Machine$longdouble.digits,64L), .Machine$longdouble.eps == 2^-63)"
    } else {
        "stopifnot(identical(.Machine$sizeof.longdouble,8L), is.null(.Machine$longdouble.digits))"
    };
    session.eval_script(checks).unwrap();
    session
        .eval_script(
            "stopifnot(unname(capabilities('long.double')) == !is.null(.Machine$longdouble.digits))",
        )
        .unwrap();
}
