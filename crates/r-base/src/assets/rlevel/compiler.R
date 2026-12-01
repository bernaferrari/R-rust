# R-level compiler package definitions. The pure world evaluates closures
# directly rather than through bytecode, so compilation is the identity
# transformation — GNU's cmpfun contract (a function behaving exactly as
# its input) holds without a compilation step.

cmpfun <- function(f, options = NULL) {
    if (!is.function(f))
        stop("first argument must be a function")
    f
}

compile <- function(e, env = parent.frame(), options = NULL) {
    cmpfun(e)
}

cmpprim <- function(f, options = NULL) {
    f
}

# This evaluator runs closures directly. A negative level queries the current
# setting and zero selects interpreted execution.
enableJIT <- function(level) {
    level <- as.integer(level)[1L]
    if (!is.na(level) && level > 0L)
        stop("JIT compilation is unavailable in this interpreter")
    0L
}
