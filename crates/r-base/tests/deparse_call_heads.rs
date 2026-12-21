#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn deparse_groups_operators_but_keeps_literal_and_ordinary_call_heads() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r#"
head_text <- function(x) deparse(as.call(list(x, 1L)))
stopifnot(identical(deparse((~ "~")[-1]), '"~"()'),
          identical(head_text("abc"), '"abc"(1L)'),
          identical(head_text(NULL), "NULL(1L)"),
          identical(head_text(1L), "1L(1L)"),
          identical(head_text(quote(f(x))), "f(x)(1L)"),
          identical(head_text(quote(a + b)), "(a + b)(1L)"),
          identical(head_text(quote(a %foo% b)), "(a %foo% b)(1L)"),
          identical(head_text(quote((f))), "(f)(1L)"))
"#,
        )
        .unwrap();
}
