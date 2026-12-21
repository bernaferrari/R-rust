#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn failed_function_lookup_preserves_callers_before_and_after_jit() {
    let mut session = Session::try_new().expect("initialize session");
    let out = session.eval_full(
        r##"
options(catch.script.errors=TRUE)
missingFunction()
f <- function() missingFunction(1)
f()
g <- function() f()
g()
withCallingHandlers(noSuchThing(), foo=identity)
"##,
    );
    assert!(out.error.is_none(), "{}", out.stderr);
    assert_eq!(
        out.stderr,
        r##"Error in missingFunction() : could not find function "missingFunction"
Error in missingFunction(1) : could not find function "missingFunction"
Calls: f
Error in missingFunction(1) : could not find function "missingFunction"
Calls: g -> f
Error in noSuchThing() : could not find function "noSuchThing"
Calls: withCallingHandlers
"##
    );
    session
        .eval_script(
            r##"
for (i in 1:6) {
    e <- tryCatch(f(), error=identity)
    stopifnot(inherits(e, "functionNotFoundError"),
              identical(conditionCall(e), quote(missingFunction(1))))
}
"##,
        )
        .unwrap();
}
