#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn missing_namespace_bindings_keep_the_lookup_condition_and_call() {
    Session::try_new().expect("initialize session")
        .eval_script(
            r#"
capture <- function(expr) tryCatch(expr,error=identity)
for(e in list(capture(base::lm), capture(base:::lm), capture(stats:::notfoundhere))) {
    stopifnot(inherits(e, "objectNotFoundError"),
              identical(conditionCall(e), quote(doTryCatch(return(expr), name, parentenv, handler))))
}
e <- capture(getExportedValue("base", "lm"))
stopifnot(identical(conditionMessage(e), "object 'lm' not found"),
          identical(conditionCall(e), quote(getExportedValue("base", "lm"))))
for(e in list(capture(graphics::log), capture(getExportedValue("graphics","log")))) {
    stopifnot(identical(conditionMessage(e), "'log' is not an exported object from 'namespace:graphics'"),
              inherits(e,"simpleError"), is.null(conditionCall(e)))
}
stopifnot(identical(base::log, log), identical(stats::lm, lm))
"#,
        )
        .unwrap();
}
