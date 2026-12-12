## GNU's Encoding lattice — the primitives carry the per-element
## CHARSXP marks exactly as the arrangement; no R-level shadow.

## GNU's replicate exactly: n repetitions through sapply over integer(n),
## the nullary closure capturing expr for evaluation in the parent frame.
replicate <- function(n, expr, simplify = "array")
    sapply(integer(n), eval.parent(substitute(function(...) expr)), simplify = simplify)

## As in base/R/lapply.R, keep the matched arguments in real R frames.
## The native loops evaluate FUN(X[[i]], ...) in these environments.
lapply <- function(X, FUN, ...)
{
    FUN <- match.fun(FUN)
    if(!is.vector(X) || is.object(X)) X <- as.list(X)
    .Internal(lapply(X, FUN))
}

vapply <- function(X, FUN, FUN.VALUE, ..., USE.NAMES = TRUE)
{
    FUN <- match.fun(FUN)
    if(!is.vector(X) || is.object(X)) X <- as.list(X)
    .Internal(vapply(X, FUN, FUN.VALUE, USE.NAMES))
}

sapply <- function(X, FUN, ..., simplify = TRUE, USE.NAMES = TRUE)
{
    FUN <- match.fun(FUN)
    answer <- lapply(X = X, FUN = FUN, ...)
    if(USE.NAMES && is.character(X) && is.null(names(answer)))
	names(answer) <- X
    if(!isFALSE(simplify))
	simplify2array(answer, higher = (simplify == "array"))
    else answer
}

simplify2array <- function(x, higher = TRUE, except = c(0L, 1L))
{
    if (!length(x)) return(x)
    if (length(common.len <- unique(lengths(x))) > 1L)
        return(x)
    except <- as.integer(except)
    except <- except[except <= 1L]
    if ((common.len == 1L) && (1L %in% except)) {
        n <- length(x)
        r <- unlist(x, recursive = FALSE)
        if (length(r) == n) r else x
    }
    else if (!(common.len %in% except)) {
        n <- length(x)
        r <- unlist(x, recursive = FALSE, use.names = FALSE)
        if (is.null(r))
            x
        else if (higher && length(c.dim <- unique(lapply(x, dim))) == 1 &&
                 is.numeric(c.dim <- c.dim[[1L]]) &&
                 prod(d <- c(c.dim, n)) == length(r)) {
            iN1 <- is.null(n1 <- dimnames(x[[1L]]))
            n2 <- names(x)
            dnam <-
                if (!(iN1 && is.null(n2)))
                    c(if (iN1) rep.int(list(n1), length(c.dim)) else n1,
                      list(n2))
            array(r, dim = d, dimnames = dnam)
        } else if (prod(d <- c(common.len, n)) == length(r))
            array(r, dim = d,
                  dimnames = if (!(is.null(n1 <- names(x[[1L]])) &
                  is.null(n2 <- names(x)))) list(n1, n2))
        else x
    }
    else x
}

Vectorize <- function(FUN, vectorize.args = arg.names, SIMPLIFY = TRUE,
                      USE.NAMES = TRUE)
{
    arg.names <- as.list(formals(FUN))
    arg.names[["..."]] <- NULL
    arg.names <- names(arg.names)

    vectorize.args <- as.character(vectorize.args)

    if (!length(vectorize.args)) return(FUN)

    if (!all(vectorize.args %in% arg.names))
        stop("must specify names of formal arguments for 'vectorize'")

    collisions <- arg.names %in% c("FUN", "SIMPLIFY", "USE.NAMES",
                                   "vectorize.args")
    if (any(collisions))
        stop(sQuote("FUN"), " may not have argument(s) named ",
             paste(sQuote(arg.names[collisions]), collapse = ", "))
    rm(arg.names, collisions)
    (function() {
    FUNV <- function() {
        args <- lapply(as.list(match.call())[-1L], eval, parent.frame())
        names <- names(args) %||% character(length(args))
        dovec <- names %in% vectorize.args
        do.call("mapply", c(FUN = FUN,
                            args[dovec],
                            MoreArgs = list(args[!dovec]),
                            SIMPLIFY = SIMPLIFY,
                            USE.NAMES = USE.NAMES))
    }
    formals(FUNV) <- formals(FUN)
    environment(FUNV) <- parent.env(environment())
    FUNV
    })()
}

write <- function(x, file = "data", ncolumns = if (is.character(x)) 1 else 5,
                  append = FALSE, sep = " ")
    cat(x, file = file, sep = c(rep.int(sep, ncolumns - 1), "\n"),
        append = append)

rapply <- function(object, f, classes = "ANY", deflt = NULL,
                   how = c("unlist", "replace", "list"), ...)
{
    how <- match.arg(how)
    if (!typeof(object) %in% c("list", "expression"))
        stop("'object' must be a list or expression")
    if (!is.function(f)) stop("invalid 'f' argument")
    if (!is.character(classes)) stop("invalid 'classes' argument")
    any_class <- length(classes) && identical(classes[[1L]], "ANY")
    rec <- function(x) {
        if (is.null(x)) return(if (how == "replace") NULL else list())
        if (typeof(x) %in% c("list", "expression")) {
            res <- lapply(x, rec)
            if (how == "replace") {
                if (is.expression(x)) res <- as.expression(res)
                attributes(res) <- attributes(x)
            }
            return(res)
        }
        if (any_class || any(class(x) %in% classes)) f(x, ...)
        else if (how == "replace") x
        else deflt
    }
    # Let unlist build compound names from the nested list.
    res <- rec(object)
    if (how == "unlist") unlist(res, recursive = TRUE) else res
}
