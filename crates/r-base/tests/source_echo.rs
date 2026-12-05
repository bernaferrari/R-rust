#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn source_echo_uses_retained_source_lines_like_gnu() {
    let mut session = Session::new();
    let script = r#"options(keep.source=TRUE)
f <- tempfile()
writeLines(c('# comment', '2+3', 'x <- 7', 'pi', '# tail'), f)
source(f, echo=TRUE)
"#;
    let output = session.eval_script(script).expect("source echo probe");
    assert_eq!(
        output,
        concat!(
            "\n",
            "> # comment\n",
            "> 2+3\n",
            "[1] 5\n",
            "\n",
            "> x <- 7\n",
            "\n",
            "> pi\n",
            "[1] 3.141593\n",
            "\n",
            "> # tail\n",
        )
    );
}
