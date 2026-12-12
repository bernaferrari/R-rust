# Historical evaluation and binding differential, EVL-01 through EVL-20.
probe <- function(id, value) {
    cat(id, "\n", sep="")
    tryCatch(withCallingHandlers(dput(value), warning=function(w) {
        cat("warning ", conditionMessage(w), "\n", sep="")
        invokeRestart("muffleWarning")
    }), error=function(e) cat("error ", conditionMessage(e), "\n", sep=""))
}
a <- 5L
inspect <- function(x) list(substitute(x), x)
probe("01", do.call(inspect, list(quote(a))))
probe("01-quote", do.call(inspect, list(quote(a)), quote=TRUE))
probe("01-list", do.call(inspect, list(list(x=quote(a)))))
probe("01-fun", do.call(function(x) x(4),list(function(x) x+1)))
probe("02", { a <- character(); for (i in factor(c("a","b","a"))) a <- c(a,i); a })
probe("03", match.arg(c("foo","bar"), c("foo","bar","baz"), several.ok=TRUE))
probe("03-length", match.arg(c("foo","baz"), c("foo","bar","baz")))
f <- function(x) { before <- missing(x); x <- 1; c(before, missing(x)) }
probe("04", f())
e <- new.env()
counter <- 0L
binding <- function(value) if (missing(value)) counter else counter <<- value+1L
makeActiveBinding("foo", binding, e)
probe("05", {assign("foo", 8L, envir=e); c(counter, e$foo, bindingIsActive("foo", e))})
with.special <- function(data,expr,...) "dispatched"
probe("06", with(structure(list(x=1),class="special"),x))
e$x <- 3
probe("06-env", with(e, x+1))
probe("06-pair", with(pairlist(x=3), x+1))
probe("07", eval(quote(x+1), pairlist(x=3)))
probe("07-invalid", eval(quote(x), "bad"))
probe("07-logical", eval(quote(x), TRUE))
probe("07-na", eval(quote(x), NA_integer_))
probe("07-length", eval(quote(x), 1:2))
probe("07-range", eval(quote(x), 1000))
probe("07-null", eval(quote(x), NULL, e))
probe("07-enclos", eval(quote(x), e, FALSE))
frame.test <- function() {
    a <- 17L
    c(eval(quote(a), 0L), eval(quote(a), 1L), eval(quote(a), -1))
}
frames <- frame.test()
probe("07-frames", frames)
probe("08", switch(character(), one=1, two=2))
probe("08-factor", switch(factor("b"), a=1, b=2))
probe("09", (function(a) a)())
probe("09-nonfun", (1)(2))
probe("09-lookup", ghost_symbol)
probe("09-force", (function(x=x) x)())
probe("10", while(NA) {break})
f <- function(x) identical(substitute(x), quote(expr=))
probe("11", f())
g <- function(x,y,...) UseMethod("g")
g.a <- function(x,y,...) NextMethod(y=99, z=22)
g.b <- function(x,y,...) list(y, ...)
probe("12", g(structure(1,class=c("a","b")), 2,z=1))
f <- function(x,...) match.call(expand.dots=FALSE)
probe("13", f(1,2+3,b=4))
delay <- new.env()
attempt <- 0L
delayedAssign("x", {attempt <<- attempt + 1L; if(attempt==1L) stop("first"); 23L}, assign.env=delay)
probe("14", delay$x)
probe("14-retry", delay$x)
probe("14-done", delay$x)
cat("15\n")
tryCatch(return(42), error=function(e) cat(conditionMessage(e), "\n",sep=""))
probe("16", identical(activeBindingFunction("foo",e),binding))
probe("16-active", bindingIsActive("foo",e))
probe("16-locked", bindingIsLocked("foo",e))
probe("16-normal", activeBindingFunction("x",e))
probe("16-absent", activeBindingFunction("absent",e))
old <- options(warnPartialMatchArgs=TRUE,warnPartialMatchDollar=TRUE,warnPartialMatchAttr=TRUE)
f <- function(alphabet) alphabet
probe("17-args", f(al=3))
probe("17-dollar", list(alphabet=4)$al)
probe("17-attr", attr(structure(1,alphabet=5),"al"))
probe("17-exact", c(f(alphabet=1),list(alphabet=2)$alphabet,attr(structure(1,alphabet=3),"alphabet")))
probe("17-ambiguous", list(alphabet=2,alpha=4)$al)
probe("17-ambiguous-args", (function(abc,abd) NULL)(a=1))
probe("17-pair", pairlist(alphabet=4)$al)
probe("17-exact-attr", attr(structure(1,alphabet=5),"al",exact=TRUE))
probe("17-primitive", attr(structure(1,alphabet=5), wh="al"))
options(old)
probe("17-restored", c(f(al=1), list(alphabet=2)$al,attr(structure(1,alphabet=3),"al")))
outer <- sys.parent(-1)
check_parent <- function() sys.parent(-1)
inner <- check_parent()
probe("18", c(outer, inner))
# The only reference to the evaluation environment is a forced promise.
finished <- FALSE
delayed <- new.env()
holder <- new.env()
invisible(reg.finalizer(holder, function(e) finished <<- TRUE))
delayedAssign("value", 42, eval.env=holder, assign.env=delayed)
invisible(delayed$value)
rm(holder)
invisible(gc())
invisible(gc())
probe("19", c(finished, delayed$value == 42))
f <- function(required) required
capture_missing <- function(e) {
    cat(paste(class(e), collapse="/"), paste(names(e), collapse="/"), "\n", sep="|")
    is.symbol(e$name) && identical(e$name, quote(required))
}
probe("20", tryCatch(f(),missingArgError=capture_missing))
f <- function(required) get("required")
probe("20-get", tryCatch(f(),missingArgError=capture_missing))
# Dynamic returns still work while evaluating an expression or on.exit.
probe("15-eval", eval(quote(return(13))))
probe("15-exit", (function() { on.exit(return(21)); 4 })())
probe("15-arity", return(1,2))
probe("16-symbol", identical(activeBindingFunction(quote(foo), e), binding))
probe("16-regular", makeActiveBinding("x", binding, e))
probe("16-invalid", makeActiveBinding("bad", 1, e))
lockBinding("foo", e)
probe("16-lock", assign("foo", 8L, envir=e))
unlockBinding("foo", e)
child <- new.env(parent=e)
probe("05-inherits", { assign("foo", 18L, envir=child, inherits=TRUE); c(counter, e$foo, bindingIsActive("foo",e)) })
probe("05-gc", {
    sink <- new.env()
    makeActiveBinding("write", function(value) {
        gc()
        sink$seen <- value
        NULL
    }, sink)
    v <- assign("write", list(a=13L), envir=sink)
    identical(v, sink$seen) && bindingIsActive("write", sink)
})
# GNU installs the pending-promise record after the retry warning.
retries <- 0L
delayedAssign("again", {
    retries <<- retries+1L
    if (retries == 1L) stop("first")
    gc()
    27L
}, assign.env=delay)
probe("14-start", delay$again)
invisible(gc())
probe("14-handler", tryCatch(delay$again,warning=function(w) conditionMessage(w)))
probe("14-interrupted-warning", withCallingHandlers(delay$again,warning=function(w) {gc();invokeRestart("muffleWarning")}))
probe("14-cached", c(retries, delay$again))
delayedAssign("resume", {
    retries <<- retries+1L
    if(retries==2L) stop("first")
    gc()
    27L
},assign.env=delay)
probe("14-start-gc", delay$resume)
invisible(gc())
probe("14-resume", withCallingHandlers(delay$resume, warning=function(w) {
    gc()
    invokeRestart("muffleWarning")
}))
probe("14-cached-gc", c(retries,delay$resume))
probe("default-after-force", local({
    read <- function(x=numeric()) {
        before <- missing(x)
        force(x)
        gc()
        forced <- missing(x)
        x <- 1
        c(before, forced, missing(x))
    }
    list(read(), read(NULL), read(numeric()))
}))
probe("forced-default-ts", as.numeric(ts(1:4)))
