#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn derivative_table_matches_the_gnu_oracle_byte_exactly() {
    let mut session = Session::new();
    let output = session
        .eval_script(include_str!(
            "../../r-runtime/tests/fixtures/deriv-table-audit.R"
        ))
        .expect("derivative table audit");
    assert_eq!(
        output,
        include_str!("../../r-runtime/tests/fixtures/deriv-table-audit.out")
    );
}
