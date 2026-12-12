#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn compiled_missing_formal() {
    Session::new()
        .eval_script(
            r##"
err <- function(x) tryCatch(force(x),error=identity)
verify <- function(e, kind, name, call) {
    stopifnot(identical(class(e), c(kind, "missingArgError", "error", "condition")),
              identical(e$name, name), identical(conditionCall(e),call))
}
verify(err(rep.int(,2)), "getvarError", quote(x), quote(rep.int(,2)))
alias <- rep.int
verify(err(alias(1:2,)), "getvarError", quote(times), quote(alias(1:2,)))
verify(err(rep_len()), "getvarError", quote(x), quote(rep_len()))
verify(err(lengths()), "getvarError", quote(x), quote(lengths()))
verify(err(identity()), "getvarError", quote(x), quote(identity()))
plain <- function(x) .Internal(rep.int(x, 2))
environment(plain) <- asNamespace("base")
verify(err(plain()), "evalError", quote(x), quote(plain()))
forward <- function(x) rep.int(x, 1L)
verify(err(forward()), "evalError", quote(x), quote(forward()))
compiled <- compiler::cmpfun(function(x) x)
verify(err(compiled()), "getvarError", quote(x), quote(compiled()))
verify(err(eval(quote(expr=))),"evalError",NULL,quote(eval(quote(expr=))))
"##,
        )
        .unwrap();
}
