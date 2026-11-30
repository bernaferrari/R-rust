# GNU's bindtextdomain exactly as the domain-directory registry arranges.
.bindtextdomain.store <- new.env()
bindtextdomain <- function(domain, dirname) {
    if (missing(domain) || is.null(domain)) {
        return(if (missing(dirname) || is.null(dirname)) TRUE else "")
    }
    current <- if (exists(domain, envir = .bindtextdomain.store, inherits = FALSE)) {
        get(domain, envir = .bindtextdomain.store, inherits = FALSE)
    } else {
        ""
    }
    if (!missing(dirname) && !is.null(dirname)) {
        assign(domain, dirname, envir = .bindtextdomain.store)
        return(invisible(dirname))
    }
    current
}

