print(.class2(1:3))
print(.class2(structure(1, class = "x")))
print(gc.time())
g <- gc(reset=TRUE)
print(rownames(g))
dput(colnames(g)[1:4])
print(all(g[,1] > 0))
print(all(g[,2] > 0))
print(all(g[,1] <= g[,"max used"]))
elapsed <- gc.time(FALSE)
invisible(gc())
print(identical(elapsed, gc.time(FALSE)))
print(length(elapsed))
print(elapsed[3] >= 0)
print(tryCatch(gc.time(NA), error=conditionMessage))

# GNU's disabled profiling build still forces arguments in call order.
show_error <- function(expr) tryCatch({force(expr); NULL}, error=conditionMessage)
print(show_error(gc.time(c(TRUE,FALSE))))
print(show_error(gc.time(list(TRUE))))
print(show_error(gc.time(quote(a+b))))
print(show_error(gc.time("t")))
print(show_error(gc.time(FALSE, 1L, stop("third"))))
print(show_error(gc.time(other=stop("first"))))
print(show_error(gc.time(FALSE, )))
print(length(gc.time(on=FALSE, TRUE, 2L)))
if (!capabilities("profmem")) {
    msg <- "R was not compiled with support for memory profiling"
    stopifnot(identical(show_error(tracemem(1L)),msg),
              identical(show_error(untracemem(1L)),msg),
              identical(show_error(tracemem(other=1L)), "supplied argument name 'other' does not match 'x'"),
              identical(show_error(untracemem(1L,2L)), "2 arguments passed to 'untracemem' which requires 1"),
              identical(show_error(retracemem(1L, NULL, stop("third"))), "third"),
              identical(withVisible(retracemem(1L)),list(value=NULL, visible=FALSE)))
}

# Inspection output is allocator-specific. Check its value and visibility.
inspected <- function(expr, expected) {
    lines <- capture.output(res <- withVisible(expr))
    stopifnot(length(lines) > 0L, !res$visible, identical(res$value, expected))
}
inspected(.Internal(inspect()), NULL)
inspected(.Internal(inspect(pairlist(a=1L,b=2L), 0L)), pairlist(a=1L,b=2L))
inspected(.Internal(inspect(quote(x))), quote(x))
inspected(.Internal(inspect(1:10, 0L, 1L, "extra")), 1:10)
stopifnot(identical(show_error(.Internal(inspect(1:2, , 1L))), "argument 2 is empty"),
          identical(show_error(.Internal(inspect(1:2,0L,1L,stop("fourth")))), "fourth"),
          identical(show_error(.Internal(address(1L,2L))), "2 arguments passed to .Internal(address) which requires 1"))
