#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn tagged_calls_preserve_forcing_dispatch_and_forwarded_promises() {
    Session::try_new().expect("initialize session").eval_script(r#"
invisible(compiler::enableJIT(0L))
l <- compiler::cmpfun(function(x, ...) target(q=, r=x, ...))
f <- compiler::cmpfun(function(x, ...) target(..., y=x, ...))
g <- compiler::cmpfun(function(x) target(b=x, a=7L, z=TRUE, i=FALSE, j=NULL))
h <- compiler::cmpfun(function(x, ...) target(x, ..., x))
empty <- compiler::cmpfun(function() target())
target <- function(q=1L,r,...) {
    invisible(gc())
    list(missing(q), q, substitute(r), r, list(...), sys.call())
}
stopifnot(identical(l(7L, w=8L),list(TRUE,1L,quote(x),7L,list(w=8L),quote(target(q=,r=x,...)))))
target <- function(...) { invisible(gc()); 42L }
stopifnot(identical(h(stop("unused"),stop("unused dots")),42L),identical(empty(),42L))
target <- list
events <- character()
note <- function(key,value) { events <<- c(events,key); invisible(gc()); value }
v <- f(note("x",5L), a=note("dots",3L))
stopifnot(identical(events,c("dots","x")),identical(v,list(a=3L,y=5L,a=3L)))
stopifnot(identical(g(9L),list(b=9L,a=7L,z=TRUE,i=FALSE,j=NULL)))
stopifnot(identical(h(3L),list(3L,3L)), identical(empty(),list()))
a <- tryCatch(l(7L,w=8L),error=identity)
stopifnot(identical(conditionMessage(a),"argument 1 is empty"),identical(conditionCall(a),quote(target(q=,r=x,...))))
b <- tryCatch(h(2L, test=3L, , end=4L),error=identity)
stopifnot(inherits(b,"missingArgError"),identical(conditionMessage(b),"argument is missing, with no default"),
          identical(conditionCall(b),quote(h(2L, test=3L, , end=4L))))
target <- quote
special <- compiler::cmpfun(function(x) target(expr=x))
stopifnot(identical(special(stop("not evaluated")),quote(x)))
target <- function(...) list(substitute(list(...)),list(...))
restored <- unserialize(serialize(f,NULL))
invisible(gc())
stopifnot(identical(restored(3L, w=5L),list(quote(list(w=5L,y=x,w=5L)),list(w=5L,y=3L,w=5L))))
"#).unwrap();
}

// GNU R v12 disassembly, including the tag operands and positions in the
// constant pool. A source-only fallback cannot produce these code objects.
#[test]
fn emitted_call_frames_match_gnu() {
    let output = Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
invisible(compiler::enableJIT(0L))
for (f in list(function(x,...) target(b=x,a=7L,z=TRUE,i=FALSE,j=NULL),
               function(x,...) target(q=,r=x,...), function(...) target(a=...), function() target(),
               function(x,...) { target(x,...);target(q=,r=1L) })) {
    tryCatch({
    invisible(capture.output(d <- compiler::disassemble(compiler::cmpfun(f))))
    cat(vapply(d[[2]],as.character,""),"\n")
    },error=function(e)cat(conditionMessage(e),"\n"))
}
"#,
        )
        .unwrap();
    assert_eq!(
        output,
        concat!(
            "12 GETFUN.OP 1 MAKEPROM.OP 2 SETTAG.OP 3 PUSHCONSTARG.OP 4 SETTAG.OP 5 PUSHTRUEARG.OP SETTAG.OP 6 PUSHFALSEARG.OP SETTAG.OP 7 PUSHNULLARG.OP SETTAG.OP 8 CALL.OP 0 RETURN.OP \n",
            "12 GETFUN.OP 1 DOMISSING.OP SETTAG.OP 2 MAKEPROM.OP 3 SETTAG.OP 4 DODOTS.OP CALL.OP 0 RETURN.OP \n",
            "12 GETFUN.OP 1 DODOTS.OP CALL.OP 0 RETURN.OP \n",
            "12 GETFUN.OP 1 CALL.OP 0 RETURN.OP \n",
            "12 GETFUN.OP 1 MAKEPROM.OP 3 DODOTS.OP CALL.OP 2 POP.OP GETFUN.OP 1 DOMISSING.OP SETTAG.OP 5 PUSHCONSTARG.OP 6 SETTAG.OP 7 CALL.OP 4 RETURN.OP \n",
        )
    );
}
