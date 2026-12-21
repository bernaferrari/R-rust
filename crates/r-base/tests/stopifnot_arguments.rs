#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn check_exclusive_forms_before_forcing_local_and_keep_computed_arguments_alive() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
err <- function(x) tryCatch(x, error=conditionMessage)
msg <- "Only one of 'exprs', 'exprObject' or expressions, not more"
stopifnot(identical(err(stopifnot(stop("first"), exprs={TRUE}, local=stop("second"))),msg),
          identical(err(stopifnot(exprObject=stop("first"), exprs=stop("second"))), msg),
          identical(err(stopifnot(TRUE, exprObject=expression(TRUE))), msg),
          identical(err(stopifnot(allow.logical0=FALSE)), "allow.logical0"))
stopifnot(TRUE,local=stop("must not force"))
for (invalid in list(0, NA, logical(), c(TRUE,FALSE), NULL))
    stopifnot(identical(err(stopifnot(exprs={TRUE}, local=invalid)),
                        "'local' must be TRUE, FALSE or an environment"))
flag <- TRUE
(function() {
    flag <- FALSE
    stopifnot(exprs={flag},local=FALSE)
    stopifnot(exprObject=expression(!flag),local=TRUE)
    stopifnot(exprObject={gc();expression(flag, {gc(); flag})},
               local=list2env(list(flag=TRUE),parent=baseenv()))
})()
"#,
        )
        .unwrap();
}
