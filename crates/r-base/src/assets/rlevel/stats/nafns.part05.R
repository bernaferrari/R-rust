# GNU's naprint exactly — the missingness message arrangement.
naprint <- function(x, ...) {
    if (inherits(x, "omit") || inherits(x, "exclude")) {
        word <- if (length(x) == 1) "observation" else "observations"
        return(paste(length(x), word, "deleted due to missingness"))
    }
    ""
}

