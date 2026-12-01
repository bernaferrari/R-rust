nobs <- function(object, ...) UseMethod("nobs")
nobs.default <- function(object, use.fallback = FALSE, ...) {
    # GNU's arrangement exactly — the nobs element first, n.obs second,
    # then the fallback lattice through weights and residuals.
    if (!is.null(object[["nobs"]])) return(object[["nobs"]])
    if (!is.null(object[["n.obs"]])) return(object[["n.obs"]])
    if (use.fallback) {
        if (!is.null(object[["weights"]])) return(sum(object[["weights"]] != 0))
        if ("residuals" %in% names(object)) return(NROW(object$residuals))
    }
    stop("no 'nobs' method is available")
}
# GNU's nobs.lm exactly — the fallback lattice enabled for model objects.
nobs.lm <- function(object, use.fallback = TRUE, ...) nobs.default(object, use.fallback = use.fallback, ...)

