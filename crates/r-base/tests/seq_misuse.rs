#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn seq_with_by_rejects_vector_from_like_gnu() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"cat(tryCatch(seq(1:50, by=5), error=function(e) conditionMessage(e)), '\n')
cat(tryCatch(seq(numeric(0), by=2), error=function(e) conditionMessage(e)), '\n')
"#,
        )
        .expect("seq misuse probe");
    assert_eq!(
        output,
        "'from' must be of length 1 \n'from' must be of length 1 \n"
    );
}
