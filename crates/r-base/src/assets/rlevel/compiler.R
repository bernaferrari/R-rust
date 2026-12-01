# The compiler shares the session's portable evaluator and call dispatcher.
cmpfun <- function(f, options = NULL) {
    .Internal(rportCompileFunction(f))
}

compile <- function(e, env = parent.frame(), options = NULL) {
    cmpfun(e)
}

cmpprim <- function(f, options = NULL) {
    f
}

enableJIT <- function(level) .Internal(enableJIT(as.integer(level)))
