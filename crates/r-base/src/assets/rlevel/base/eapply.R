# Adapted from GNU R src/library/base/R (GPL-2.0-or-later).
eapply <- function(env, FUN, ..., all.names = FALSE, USE.NAMES = TRUE) {
    FUN <- match.fun(FUN)
    if (!is.environment(env)) stop("argument must be an environment")
    values <- .Internal(env2list(env, all.names, FALSE))
    if (!USE.NAMES) names(values) <- NULL
    lapply(values, FUN, ...)
}
