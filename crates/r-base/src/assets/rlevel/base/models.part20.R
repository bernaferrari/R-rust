# GNU's model.weights exactly — the (weights) extraction exactly as the
# arrangement arranges.
model.weights <- function(x) x[["(weights)"]]

# GNU's reformulate exactly — the formula construction exactly as the
# term lattice arranges.
reformulate <- function(termlabels, response = NULL, intercept = TRUE, env = parent.frame()) {
    rhs <- paste(termlabels, collapse = "+")
    if (!intercept) rhs <- paste0(rhs, "+0")
    text <- if (is.null(response)) paste0("~", rhs) else paste0(response, "~", rhs)
    eval(parse(text = text)[[1]])
}


# GNU's formula generic exactly — the terms extraction lattice.
formula <- function(x, ...) UseMethod("formula")

# GNU's model.offset exactly — the (offset) extraction exactly as the
# arrangement arranges.
model.offset <- function(x) x[["(offset)"]]


# GNU's is.empty.model exactly — the empty-rhs lattice exactly as the
# terms arrangement arranges.
is.empty.model <- function(x) {
    if (length(x) == 2) {
        rhs <- x[[2]]
    } else {
        rhs <- x[[3]]
    }
    txt <- deparse(rhs)
    txt %in% c("0", "-1", "1 - 1") || identical(txt, "0")
}

# GNU's as.formula exactly — the string/character coercion exactly as the
# formula lattice arranges.
as.formula <- function(x, env = parent.frame()) {
    if (inherits(x, "formula")) return(x)
    if (is.character(x)) {
        return(eval(parse(text = x[1])[[1]]))
    }
    ## GNU's object coercion exactly — model objects extract through the
    ## formula generic's terms lattice rather than passing through raw.
    if (is.object(x) || !is.null(x$terms) || !is.null(x$formula)) {
        f <- formula(x)
        if (!is.null(f)) return(f)
    }
    x
}


# GNU's formula.character exactly — the string coercion exactly as the
# formula lattice arranges.
formula.character <- function(x, ...) as.formula(x)


