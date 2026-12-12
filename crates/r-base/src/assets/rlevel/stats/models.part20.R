# GNU's model.weights exactly — the (weights) extraction exactly as the
# arrangement arranges.
model.weights <- function(x) x[["(weights)"]]

# GNU's reformulate exactly — the formula construction exactly as the
# term lattice arranges.
reformulate <- function(termlabels, response = NULL, intercept = TRUE, env = parent.frame())
{
    ## an extension of formula.character()
    if (!is.character(termlabels))
        stop("'termlabels' must be a character vector")
    if (intercept && !length(termlabels)) termlabels <- "1"
    termtext <- paste(termlabels, collapse = "+")
    if (!intercept) termtext <- paste(termtext, "- 1")
    terms <- str2lang(termtext)
    fexpr <- if (is.null(response))
        call("~", terms)
    else call("~",
              ## response can be a symbol or call as Surv(ftime, case)
              if (is.character(response)) {
                  if (length(response) != 1)
                      stop(gettextf("'%s' must be a character string", "response"), domain = NA)
                  tryCatch(str2lang(response),
                           error = function(e) {
                               sc <- sys.calls()
                               sc1 <- lapply(sc, `[[`, 1L)
                               isF <- function(cl) is.symbol(cl) && cl == quote(reformulate)
                               reformCall <- sc[[match(TRUE, vapply(sc1, isF, NA))]]
                               warning(warningCondition(message = paste(sprintf(
                                   "Unparseable 'response' \"%s\"; use is deprecated.  Use as.name(.) or `..`!",
                                   response),
                                   conditionMessage(e), sep = "\n"),
                                   class = c("reformulate", "deprecatedWarning"),
                                   call = reformCall))
                               as.symbol(response)
                           })
              }
              else response,
              terms)
    formula(fexpr, env)
}


# GNU's formula generic exactly — the terms extraction lattice.
formula <- function(x, ...) UseMethod("formula")

# Offsets can come from the model call and from one or more terms.
model.offset <- function(x) {
    offsets <- attr(attr(x, "terms"), "offset")
    if (length(offsets)) {
        ans <- .subset2(x, "(offset)") %||% 0
        for (i in offsets) ans <- ans + x[[i]]
    } else ans <- .subset2(x, "(offset)")
    if (!is.null(ans) && !is.numeric(ans))
        stop("'offset' must be numeric")
    ans
}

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

# GNU's as.formula exactly — character input parses through the formula
# method lattice, then receives the caller-supplied environment exactly as
# models.R arranges. An object already inheriting from formula passes
# through unchanged.
as.formula <- function(object, env = parent.frame())
{
    if (inherits(object, "formula"))
        object
    else {
        rval <- formula(object, env = baseenv())
        if (identical(environment(rval), baseenv()) || !missing(env))
            environment(rval) <- env
        rval
    }
}


# GNU's active formula.character exactly — the string coercion exactly as
# the formula lattice arranges, including the legacy length/assignment and
# extraneous-parenthesis deprecations.
formula.character <- function(x, env = parent.frame(), ...)
{
    ff <- if (length(x) > 1L) {
        .Deprecated(msg =
            "Using formula(x) is deprecated when x is a character vector of length > 1.\n  Consider formula(paste(x, collapse = \" \")) instead.")
        str2expression(x)[[1L]]
    } else {
        str2lang(x)
    }
    if (!is.call(ff))
        stop(gettextf("invalid formula %s: not a call", deparse2(x)), domain = NA)
    ## else
    if (is.symbol(c. <- ff[[1L]]) && c. == quote(`~`)) {
        ## perfect
    } else {
        if (is.symbol(c.)) { ## back compatibility
            ff <- if (c. == quote(`=`)) {
                .Deprecated(msg = gettextf(
                    "invalid formula %s: assignment is deprecated",
                    deparse2(x)))
                ff[[3L]] # RHS of "v = <form>"
            } else if (c. == quote(`(`) || c. == quote(`{`)) {
                .Deprecated(msg = gettextf(
                    "invalid formula %s: extraneous call to `%s` is deprecated",
                    deparse2(x), as.character(c.)))
                eval(ff)
            }
        } else
            stop(gettextf("invalid formula %s", deparse2(x)), domain = NA)
    }
    class(ff) <- "formula"
    environment(ff) <- env
    ff
}


