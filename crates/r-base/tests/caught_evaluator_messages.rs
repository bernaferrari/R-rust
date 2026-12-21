#![forbid(unsafe_code)]
use r_base::session::Session;
#[test]
fn caught_evaluator_messages() {
    Session::try_new().expect("initialize session").eval_script(r#"
direct <- tryCatch((NULL)(42L), error=identity)
g <- function() (3)(4)
nested <- tryCatch(g(), error=identity)
stopifnot(identical(conditionCall(direct), quote(doTryCatch(return(expr), name, parentenv, handler))),
          identical(conditionCall(nested), quote(g())))
bad <- tryCatch(tryCatch(stop("test"), error=NULL),error=identity)
stopifnot(identical(class(bad),c("simpleError","error","condition")),
          identical(conditionMessage(bad),"attempt to apply non-function"),
          identical(conditionCall(bad),quote(value[[3L]](cond))))
f <- function(x=x) x
recursive <- tryCatch(f(), error=identity)
stopifnot(identical(class(recursive),c("simpleError","error","condition")),
          identical(conditionMessage(recursive),
                    "promise already under evaluation: recursive default argument reference or earlier problems?"),
          identical(conditionCall(recursive),quote(f())))
"#).unwrap();
}
