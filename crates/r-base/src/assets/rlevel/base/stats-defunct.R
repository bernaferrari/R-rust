# GNU's defunct discipline exactly: plclust errors through .Defunct's
# three-line message — the function name, the replacement, and the help
# pointer — as stats arranged before removal.
plclust <- function(...) stop("'plclust' is defunct.\nUse 'plot' instead.\nSee help(\"Defunct\")", call. = FALSE)

