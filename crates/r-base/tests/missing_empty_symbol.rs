#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn missing_detects_empty_name_symbol_missingarg() {
    let mut session = Session::try_new().expect("initialize session");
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

#[test]
fn do_call_restores_missing_slots_before_matching_formals() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        f <- function(x, y = 5L) list(missing(x), missing(y), y)
        stopifnot(identical(do.call(f, alist(,)), list(TRUE,TRUE,5L)))
        x <- data.frame(a = 1:10, b = letters[1:10])
        stopifnot(identical(head(x), x[1:6,]),
                  identical(tail(x), x[5:10,]),
                  identical(head(x, c(3L,1L)), x[1:3, 1L, drop=FALSE]))
    "#,
        )
        .unwrap();
}
