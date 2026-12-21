#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn base_environment_wrapper_and_internal_caller_agree() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
stopifnot(typeof(base::environment) == "closure",
          identical(environment(environment),.BaseNamespaceEnv),
          identical(body(environment), quote(.Internal(environment(fun)))),
          identical(environment(),globalenv()),identical(environment(NULL),globalenv()),
          identical(environment(function() 1L),globalenv()), is.null(environment(sum)))
e <- new.env()
stopifnot(identical(evalq(environment(), e),e),
          identical(evalq(environment(NULL), e),e),
          identical(do.call(environment, list(), envir=e),e))
f <- function(x=environment()) {
    here <- environment()
    stopifnot(identical(environment(NULL),here),
              identical(environment(function() 1),here),
              identical(environment(~x),here),
              !identical(here,globalenv()))
    identical(x,here)
}
stopifnot(f(), !f(environment()))
direct <- function() .Internal(environment(NULL))
stopifnot(identical(direct(),globalenv()),
          identical(tryCatch(.Internal(environment()),error=conditionMessage),
                    "0 arguments passed to .Internal(environment) which requires 1"),
          identical(tryCatch(.Internal(environment(1,2)),error=conditionMessage),
                    "2 arguments passed to .Internal(environment) which requires 1"),
          identical(tryCatch(.Internal(environment(1,stop('forced'))),error=conditionMessage),
                    "forced"))
"#,
        )
        .unwrap();
}
