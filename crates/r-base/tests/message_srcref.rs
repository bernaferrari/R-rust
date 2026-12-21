#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn simple_messages_keep_the_invoking_statement_without_leaking_source_locations() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
capture <- function(f) tryCatch(f(), message=conditionCall)
make <- function(text,keep=TRUE) eval(parse(text=text,keep.source=keep)[[1L]])
f <- make("function() {\n  if (TRUE) message('inside')\n}")
original <- body(f)[[2]][[3]]
h <- capture(f)
invisible(gc())
ref <- attr(h, "srcref")
stopifnot(identical(as.integer(ref), c(2L,3L,2L,29L,3L,29L,2L,2L)),
          inherits(ref,"srcref"), inherits(attr(ref,"srcfile"),"srcfilecopy"),
          is.null(attr(original,"srcref")),
          is.null(attr(body(f)[[2]][[3]],"srcref")))
inline <- make("function() message('inline')")
stopifnot(identical(attr(capture(inline),"srcref"),attr(inline,"srcref")))
supplied <- make("function() message(simpleMessage('provided',quote(original())))")
stopifnot(identical(capture(supplied),quote(original())))
plain <- make("function() message('plain')",FALSE)
wrapper <- make("function() {plain()}")
indirect <- make("function() eval(quote(message('eval')))")
stopifnot(is.null(attr(capture(wrapper),"srcref")),
          is.null(attr(capture(indirect),"srcref")))
program <- parse(text=c("1L","message('line two')"), keep.source=TRUE)
m <- tryCatch(eval(program), message=conditionCall)
stopifnot(identical(attr(m,"srcref"),attr(program,"srcref")[[2L]]))
"#,
        )
        .unwrap();
}

#[test]
fn repeated_closure_calls_keep_the_same_statement_after_jit_compilation() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
f <- eval(parse(text="function(x) {\n x+x\n if(TRUE) message('test')\n x\n}",keep.source=TRUE)[[1]])
for (i in 1:5) {
    call <- tryCatch(f(i), message=conditionCall)
    invisible(gc())
    stopifnot(identical(attr(call, "srcref"), attr(body(f), "srcref")[[3L]]))
}
"#,
        )
        .unwrap();
}
