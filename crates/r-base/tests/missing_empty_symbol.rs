#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn missing_detects_empty_name_symbol_missingarg() {
    let mut session = Session::new();
    let output = session
        .eval_script(
            r#"argExpr <- quote(expr = )
cat(missing(argExpr), '\n')
f <- function(x, y) x
argExpr2 <- formals(f)$y
cat(missing(argExpr2), '\n')
g <- function(x, y) missing(y)
cat(g(1), '\n')
"#,
        )
        .expect("missing empty-symbol probe");
    assert_eq!(output, "TRUE \nTRUE \nTRUE \n");
}
