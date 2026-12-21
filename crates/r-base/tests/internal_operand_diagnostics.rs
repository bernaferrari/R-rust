#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn internal_operand_diagnostics() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
err <- function(x) tryCatch(force(x), error=identity)
stopifnot(inherits(err(withVisible()),"evalError"),
          inherits(err(vapply(1:2,identity)),"evalError"),
          inherits(err(vapply(1:2,FUN.VALUE=1L)),"getvarError"),
          inherits(err(lapply(FUN=identity)),"getvarError"),
          inherits(err(rep.int(,2)), "getvarError"),
          inherits(err(withVisible(rep.int(,2))), "getvarError"))
check <- function(x, index) {
    e <- err(x)
    stopifnot(identical(conditionCall(e),substitute(x)),
              identical(conditionMessage(e), paste("argument",index,"is empty")))
}
check(.Internal(rep.int(,2)),1L)
check(.Internal(rep.int(1,)),2L)
check(.Internal(rep_len(1,)),2L)
check(.Internal(lengths(,TRUE)),1L)
"##,
        )
        .unwrap();
}
