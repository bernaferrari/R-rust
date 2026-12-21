#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn bquote_splices_expression_vectors_and_uses_explicit_environment() {
    Session::try_new().expect("initialize session").eval_script(r##"
## `class<-` was mutating outside of an assignment context
x <- c(1)
xx <- `class<-`(x, "foo")
stopifnot(identical(class(x), "numeric"))


## Can splice expression vectors with attributes -- PR#17869
local({
    exprs <- structure(expression(1, 2, 3), attr = TRUE)
    exprsSrcrefs <- parse(text = "1;2;3", keep.source = TRUE)
    stopifnot(
	identical(
	    bquote({ ..(exprs) }, splice = TRUE),
	    call("{", 1, 2, 3)
	),
	identical(
	    bquote({ ..(exprsSrcrefs) }, splice = TRUE),
	    call("{", 1, 2, 3)
	)
    )
})

stopifnot(is.function(bquote), !is.primitive(bquote),
          identical(bquote(f(.(a), ..(b), ..(c)), list(a=2,b=list(3,4),c=expression(5,6)), splice=TRUE),quote(f(2,3,4,5,6))),
          identical(bquote(.(x)+1,list(x=2)),quote(2+1)),
          identical(bquote(f(..(x))),quote(f(..(x)))),
          identical(tryCatch(bquote(..(1), splice = TRUE),error=conditionMessage),
                    "can only splice inside a call"),
          identical(tryCatch(bquote(f(..(quote(f()))), splice=TRUE),error=conditionMessage),
                    "can only splice vectors"))
"##).unwrap();
}
