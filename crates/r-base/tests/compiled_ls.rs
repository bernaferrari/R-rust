#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn compiled_base_closure_exposes_bytecode_and_its_source_body() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
tryCid <- function(expr) tryCatch(expr, error = identity)

## format(.) when there's no method gives better message:
ee <- tryCid(format(.Internal(bodyCode(ls))))
stopifnot(exprs = {
    conditionCall(ee)[[1]] == quote(format.default)
    grepl("no format() method", conditionMessage(ee), fixed=TRUE)
})
## signalled from long .Internal(...) call + "must be atomic" in R <= 3.5.x
stopifnot(identical(ls,objects),identical(environment(ls),asNamespace("base")),
          identical(typeof(.Internal(bodyCode(ls))), "bytecode"),
          identical(class(.Internal(bodyCode(ls))), "bytecode"),
          identical(class(body(ls)), "{"),
          identical(conditionMessage(ee),'Found no format() method for class "bytecode"'))
e <- new.env(parent=emptyenv())
e$a <- 1
e$.b <- 2
e$ba <- 3
stopifnot(identical(ls(e), c("a","ba")),
          identical(objects(envir=e,pattern="b",all.names=TRUE), c(".b","ba")))
 "#,
        )
        .unwrap();
}
