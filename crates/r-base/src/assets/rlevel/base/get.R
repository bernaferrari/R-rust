get <- function(x, pos = -1L, envir = as.environment(pos), mode = "any", inherits = TRUE)
    .Internal(get(x, envir, mode, inherits))

get0 <- function(x, envir = pos.to.env(-1L), mode = "any", inherits = TRUE, ifnotfound = NULL)
    .Internal(get0(x, envir, mode, inherits, ifnotfound))

exists <- function(x, where = -1, envir = if (missing(frame)) as.environment(where) else sys.frame(frame),
                   frame, mode = "any", inherits = TRUE)
    .Internal(exists(x, envir, mode, inherits))

delayedAssign <- function(x, value, eval.env=parent.frame(1), assign.env=parent.frame(1))
    .Internal(delayedAssign(x, substitute(value), eval.env, assign.env))
