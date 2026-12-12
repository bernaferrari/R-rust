# R-level base definitions, evaluated into the base environment at bootstrap

# GNU's trivial base closures exactly as base/R sources define them —
# force is the identity that evaluates its argument, the quote family
# pastes the ASCII forms the C locale arranges, noquote is the class
# wrapper, and eval.parent/evalq ride the eval envir machinery.
force <- function(x) x

withVisible <- function(x) .Internal(withVisible(x))

# GNU base/R/eval.R exactly: recursive self-calls route through the
# internal recall machinery rather than a named self reference.
Recall <- function(...) .Internal(Recall(...))

returnValue <- function(default = NULL) .Internal(returnValue(default))

# src/library/base/R/environment.R
environment <- function(fun=NULL) .Internal(environment(fun))

sys.on.exit <- function() .Internal(sys.on.exit())

callCC <- function(fun) {
    value <- NULL
    delayedAssign("throw", return(value))
    fun(function(v) { value <<- v; throw })
}

with <- function(data, expr, ...) UseMethod("with")

with.default <- function(data, expr, ...)
    eval(substitute(expr), data, enclos=parent.frame())

within <- function(data, expr, ...) UseMethod("within")

within.data.frame <- function(data, expr, ...)
{
    parent <- parent.frame()
    e <- evalq(environment(), data, parent)
    eval(substitute(expr), e)
    l <- as.list(e, all.names = TRUE)
    l <- l[!vapply(l, is.null, NA, USE.NAMES = FALSE)]
    nl <- names(l)
    del <- setdiff(names(data), nl)
    data[nl] <- l
    data[del] <- NULL
    data
}

within.list <- function(data, expr, keepAttrs = TRUE, ...)
{
    parent <- parent.frame()
    e <- evalq(environment(), data, parent)
    eval(substitute(expr), e)
    if (keepAttrs) {
        l <- as.list(e, all.names = TRUE)
        nl <- names(l)
        del <- setdiff(names(data), nl)
        data[nl] <- l
        data[del] <- NULL
        data
    } else {
        as.list(e, all.names = TRUE)
    }
}


