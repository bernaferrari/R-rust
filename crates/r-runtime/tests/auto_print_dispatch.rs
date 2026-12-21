use r_runtime::embed::PureSession;

/// GNU's auto-print behavior exactly — visible classed results dispatch
/// through the print generic with user methods running once and their
/// output bytes preserved, invisible/loop/assignment results never
/// printing, unclassed values printing structurally, and no-method
/// classed objects falling through to the attribute dump exactly as
/// PrintValueEnv arranges.
#[test]
fn auto_print_dispatches_methods_and_preserves_bytes() {
    let mut session = PureSession::try_new().expect("initialize session");
    let script = r#"print.zz <- function(x) cat("zz-method len", length(x), "\n")
structure(1:3, class="zz")
1:3
structure(5, class="nomethod")
factor(c("b","a","b"))
invisible(structure(1, class="zz"))
cat("after-invisible\n")
for (i in 1:2) structure(i, class="zz")
cat("after-loop\n")
{ structure(7, class="zz") }
print.qq <- function(x) cat("sp  \t \n")
structure(1, class="qq")
matrix(1:4, 2)
"#;
    let output = session.eval_output(script).unwrap();
    assert_eq!(
        output,
        "zz-method len 3 \n\
         [1] 1 2 3\n\
         [1] 5\n\
         attr(,\"class\")\n\
         [1] \"nomethod\"\n\
         [1] b a b\n\
         Levels: a b\n\
         after-invisible\n\
         after-loop\n\
         zz-method len 1 \n\
         sp  \t \n     [,1] [,2]\n\
         [1,]    1    3\n\
         [2,]    2    4\n"
    );
}

/// A print method's error propagates out of auto-printing exactly as
/// GNU's uncaught print.qq error halts the script — the error surfaces
/// outside any tryCatch the value's own expression wrapped.
#[test]
fn auto_print_method_errors_escape_expression_handlers() {
    let mut session = PureSession::try_new().expect("initialize session");
    let script = r#"print.qq <- function(x) stop("method-error")
tryCatch(structure(1, class="qq"), error=function(e) cat("caught\n"))
cat("never-reached\n")
"#;
    let result = session.eval_output(script);
    assert!(result.is_err());
}

#[test]
fn console_bytes_survive_nested_capture_failure_and_recovery() {
    use r_runtime::embed::RValue;
    let mut session = PureSession::try_new().expect("initialize session");
    let result = session.eval(
        r#"cat("first")
1+1
cat(" \n\nsecond\t")
invisible(42)
z <- capture.output({
  cat("line 1\n")
  y <- capture.output(cat("line 2"))
  cat("line 3")
})
dput(y)
dput(z)
cat("recovered")"#,
    );
    let expected = "first[1] 2\n \n\nsecond\t\"line 2\"\nc(\"line 1\", \"line 3\")\nrecovered";
    assert_eq!(result.stdout_bytes, expected.as_bytes());
    assert_eq!(result.emission_output, expected);
    assert_eq!(result.output, expected);
    let failed = session.eval("cat('partial  '); stop('broken')");
    assert!(matches!(failed.typed, RValue::Error(_)));
    assert_eq!(failed.stdout_bytes, b"partial  ");
    assert_eq!(failed.emission_output, "partial  ");
    let recovered = session.eval("cat('ok'); 42");
    assert_eq!(recovered.value, 42.0);
    assert_eq!(recovered.output, "ok[1] 42\n");
}
