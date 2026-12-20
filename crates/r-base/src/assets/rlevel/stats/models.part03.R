# GNU's model extraction lattice exactly — the response/offset/weights
# arrangements reading the frame exactly as the terms lattice arranges.
# GNU's model.response exactly as the model-frame extraction arranges.
model.response <- function(data, type = "any") {
    if (attr(attr(data, "terms"), "response")) {
        if (is.list(data) || is.data.frame(data)) {
            v <- data[[1L]]
            if (identical(type, "numeric")) {
                response <- .Internal(rportNumericResponse(data, v))
                if (!is.null(response)) return(response)
            }
            if (type == "numeric" && is.factor(v)) {
                warning("using type = \"numeric\" with a factor response will be ignored")
            }
            else if (type == "numeric" || type == "double") {
                if (!is.double(v) || is.object(v)) storage.mode(v) <- "double"
            }
            else if (type != "any")
                stop("invalid response type")
            if (is.matrix(v) && ncol(v) == 1L)
                dim(v) <- NULL
            if (is.object(v) && inherits(v, "AsIs"))
                v <- unclass(v)
            rows <- attr(data, "row.names")
            if (nrows <- length(rows)) {
                if (length(v) == nrows)
                  names(v) <- rows
                else if (length(dd <- dim(v)) == 2L)
                  if (dd[1L] == nrows && !length((dn <- dimnames(v))[[1L]]))
                    dimnames(v) <- list(rows, dn[[2L]])
            }
            return(v)
        }
        else stop("invalid 'data' argument")
    }
    else return(NULL)
}

# Collect levels only after validating the requested terms against the frame.
.getXlevels <- function(Terms, m) {
    vars <- attr(Terms, "variables")
    if (length(vars) > 2L) {
        found <- .Internal(rportAdditiveDesign(Terms, m, FALSE, NULL))
        if (!is.null(found)) return(found)
    }
    xvars <- vapply(vars, deparse2, "")[-1L]
    if ((yvar <- attr(Terms, "response")) > 0) xvars <- xvars[-yvar]
    if (length(xvars)) {
        xlev <- lapply(m[xvars], function(x) {
            if (is.factor(x)) levels(x)
            else if (is.character(x)) levels(as.factor(x))
        })
        xlev[!vapply(xlev, is.null, NA)]
    }
}

# GNU's extraction generics exactly as the component lattice arranges.
if (!exists("weights")) weights <- function(object, ...) UseMethod("weights")
weights.default <- function(object, ...) napredict(object$na.action, object$weights)
formula.default <- function(x, ...) {
    f <- x$formula
    if (is.null(f) && is.null(class(x))) x else f
}
terms.default <- function(x, ...) {
    x$terms %||% attr(x, "terms") %||% stop("no terms component nor attribute")
}

# GNU's terms.terms exactly — the identity extraction for objects already
# carrying the terms lattice.
terms.terms <- function(x, ...) x

# GNU's print.terms exactly — the default printing of the unclassed
# object, attributes and all, exactly as the arrangement arranges.
print.terms <- function(x, ...) {
    print.default(unclass(x), ...)
    invisible(x)
}

# GNU's labels.terms exactly as the label extraction arranges.
labels.terms <- function(object, ...) attr(object, "term.labels")
offset <- function(object) object

# GNU's default extraction methods exactly as the component lattice arranges.
coef.default <- function(object, ...) object$coefficients
fitted.default <- function(object, ...) {
    xx <- object$fitted.values
    if (is.null(xx)) xx <- object$fitted
    napredict(object$na.action, xx)
}
residuals.default <- function(object, ...) naresid(object$na.action, object$residuals)
resid <- residuals

# GNU's .MFclass exactly as the model-frame class arrangement arranges.
.MFclass <- function(x) {
    if (is.logical(x))
        return("logical")
    if (is.ordered(x))
        return("ordered")
    if (is.factor(x))
        return("factor")
    if (is.character(x))
        return("character")
    if (is.matrix(x) && is.numeric(x))
        return(paste0("nmatrix.", ncol(x)))
    if (is.numeric(x))
        return("numeric")
    return("other")
}

# GNU's .checkMFClasses exactly as the fitted-type validation arranges.
.checkMFClasses <- function(cl, m, ordNotOK = FALSE) {
    new <- vapply(m, .MFclass, "")
    new <- new[names(new) %in% names(cl)]
    if (length(new) == 0L)
        return(invisible())
    old <- cl[names(new)]
    if (!ordNotOK) {
        old[old == "ordered"] <- "factor"
        new[new == "ordered"] <- "factor"
    }
    new[new == "ordered" & old == "factor"] <- "factor"
    new[new == "factor" & old == "character"] <- "character"
    if (!identical(old, new)) {
        wrong <- old != new
        if (sum(wrong) == 1)
            stop(gettextf("variable '%s' was fitted with type \"%s\" but type \"%s\" was supplied",
                names(old)[wrong], old[wrong], new[wrong]), call. = FALSE,
                domain = NA)
        else stop(gettextf("variables %s were specified with different types from the fit",
            paste(sQuote(names(old)[wrong]), collapse = ", ")),
            call. = FALSE, domain = NA)
    }
}
