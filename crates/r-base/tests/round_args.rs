#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn round_and_signif_match_internal_formals_before_positions() {
    let mut session = Session::new();
    let output = session
        .eval_script(
            r#"cat(round(pi, 2), round(x=pi, digits=2), round(d=2, x=pi), round(pi, d=2), '\n')
cat(signif(123.456, di=4), signif(di=4, x=123.456), '\n')
cat(all.equal(round(d=2, x=pi), 3.14), '\n')
"#,
        )
        .expect("round argument matching probe");
    assert_eq!(output, "3.14 3.14 3.14 3.14 \n123.5 123.5 \nTRUE \n");
}
