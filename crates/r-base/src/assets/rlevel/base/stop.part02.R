## GNU's gettext wrapper exactly — the user-facing variadic arrangement
## riding the .Internal primitive exactly as base arranges.
gettext <- function(..., domain = NULL) {
    args <- list(...)
    .Internal(gettext(domain, unlist(args)))
}

gettextf <- function(fmt, ..., domain = NULL, trim = TRUE) {
    sprintf(gettext(fmt, domain = domain), ...)
}

