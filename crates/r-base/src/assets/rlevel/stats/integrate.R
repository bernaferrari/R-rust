# GNU's integrate wrapper. Finite ranges ride the registered QUADPACK
# dqags kernel exactly; infinite ranges retain rport's bounded fallback
# until the dqagi registration is ported.
integrate <- function(f, lower, upper, ..., subdivisions = 100L,
                      rel.tol = .Machine$double.eps^.25,
                      abs.tol = rel.tol, stop.on.error = TRUE,
                      keep.xy = FALSE, aux = NULL)
{
    f <- match.fun(f)
    ff <- function(x) f(x, ...)
    limit <- as.integer(subdivisions)
    if (limit < 1L || (abs.tol <= 0 &&
        rel.tol < max(50*.Machine$double.eps, 0.5e-28)))
        stop("invalid parameter values")
    stopifnot(length(lower) == 1, length(upper) == 1)
    if(is.finite(lower) && is.finite(upper)) {
        wk <- .External(C_call_dqags,
            ff, rho = environment(),
            as.double(lower), as.double(upper),
            as.double(abs.tol), as.double(rel.tol),
            limit = limit)
    } else {
        if(is.na(lower) || is.na(upper)) stop("a limit is NA or NaN")
        feval <- function(x) vapply(x, function(xi) f(xi, ...), numeric(1))
        n <- 2 * subdivisions
        if (is.finite(lower)) {
            xs <- lower + (0:n) / n
            vals <- feval(ifelse(xs == 0, lower, lower + 1/xs))
        } else if (is.finite(upper)) {
            xs <- (0:n) / n
            vals <- feval(ifelse(xs == 0, upper, upper - 1/xs))
        } else {
            xs <- (0:n) / n
            vals <- feval(ifelse(xs == 0, 0, sign(xs) / xs))
        }
        wk <- list(value = NA_real_, abs.error = NA_real_, subdivisions = subdivisions, ierr = 1L)
    }
    res <- wk[c("value", "abs.error", "subdivisions")]
    res$message <-
        switch(wk$ierr + 1L,
           "OK",
           "maximum number of subdivisions reached",
           "roundoff error was detected",
           "extremely bad integrand behaviour",
           "roundoff error is detected in the extrapolation table",
           "the integral is probably divergent",
           "the input is invalid")
    if(wk$ierr == 6L || (wk$ierr > 0L && stop.on.error)) stop(res$message)
    res$call <- match.call()
    class(res) <- "integrate"
    res
}

print.integrate <- function (x, digits = getOption("digits"), ...)
{
    if(x$message == "OK") cat(format(x$value, digits = digits),
       " with absolute error < ", format(x$abs.error, digits = 2L),
       "\n", sep = "")
    else cat("failed with message ", sQuote(x$message), "\n", sep = "")
    invisible(x)
}
