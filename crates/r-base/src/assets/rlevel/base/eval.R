# R-level base definitions, evaluated into the base environment at bootstrap

# GNU's trivial base closures exactly as base/R sources define them —
# force is the identity that evaluates its argument, the quote family
# pastes the ASCII forms the C locale arranges, noquote is the class
# wrapper, and eval.parent/evalq ride the eval envir machinery.
force <- function(x) x

# GNU base/R/eval.R exactly: recursive self-calls route through the
# internal recall machinery rather than a named self reference.
Recall <- function(...) .Internal(Recall(...))

returnValue <- function(default = NULL) .Internal(returnValue(default))

sys.on.exit <- function() .Internal(sys.on.exit())

callCC <- function(fun) {
    value <- NULL
    delayedAssign("throw", return(value))
    fun(function(v) { value <<- v; throw })
}

