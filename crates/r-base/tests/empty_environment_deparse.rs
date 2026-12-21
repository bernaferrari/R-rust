#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn empty_environment_deparse() {
    let output = Session::try_new().expect("initialize session")
        .eval_script(
            r##"
warnings <- character()
result <- withCallingHandlers(deparse(list(emptyenv()),control="warnIncomplete"),
    warning=function(w) {warnings <<- c(warnings,conditionMessage(w));invokeRestart("muffleWarning")})
stopifnot(identical(result, "list(<environment>)"),
          identical(warnings, "deparse may be incomplete"),
          identical(deparse(emptyenv()), deparse(new.env())),
          identical(deparse(rep(emptyenv())), "<environment>"),
          identical(deparse(as.call(list(quote(`[`),quote(x),emptyenv()))), "x[<environment>]"),
          identical(deparse(quote(x[])), "x[]"),
          identical(deparse(NULL), "NULL"))
dput(emptyenv())
dput(list(start=emptyenv(),end=NULL))
"##,
        )
        .unwrap();
    assert_eq!(
        output,
        "<environment>\nlist(start = <environment>, end = NULL)\n"
    );
}
