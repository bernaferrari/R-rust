get <- function(x, pos = -1L, envir = as.environment(pos), mode = "any", inherits = TRUE)
    .Internal(get(x, envir, mode, inherits))

get0 <- function(x, envir = pos.to.env(-1L), mode = "any", inherits = TRUE, ifnotfound = NULL)
    .Internal(get0(x, envir, mode, inherits, ifnotfound))

mget <- function(x, envir = as.environment(-1), mode = "any",
                 ifnotfound = list(function(x) stop(sprintf("value for '%s' not found", x))),
                 inherits = FALSE) {
    if (!is.character(x)) stop("invalid first argument")
    if (!length(x)) return(structure(list(), names = character()))
    if (!length(mode) %in% c(1L, length(x))) stop("wrong length for 'mode' argument")
    if (!length(ifnotfound) %in% c(1L, length(x))) stop("wrong length for 'ifnotfound' argument")
    force(envir)
    result <- lapply(seq_along(x), function(i) {
        key <- x[[i]]
        kind <- mode[[1L + (i - 1L) %% length(mode)]]
        if (exists(key, envir = envir, mode = kind, inherits = inherits))
            return(get(key, envir = envir, mode = kind, inherits = inherits))
        missing <- ifnotfound[[1L + (i - 1L) %% length(ifnotfound)]]
        if (is.function(missing)) missing(key) else missing
    })
    names(result) <- x
    result
}

exists <- function(x, where = -1, envir = if (missing(frame)) as.environment(where) else sys.frame(frame),
                   frame, mode = "any", inherits = TRUE)
    .Internal(exists(x, envir, mode, inherits))

delayedAssign <- function(x, value, eval.env=parent.frame(1), assign.env=parent.frame(1))
    .Internal(delayedAssign(x, substitute(value), eval.env, assign.env))
