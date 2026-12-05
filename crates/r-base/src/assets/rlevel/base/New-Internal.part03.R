## GNU verbatim from src/library/base/R/New-Internal.R — the public
## closure is what places NextMethod on the sys.* frame stack; the internal
## primitive underneath it receives the wrapper's literal ... forwarding.
NextMethod <- function(generic=NULL, object=NULL, ...)
    .Internal(NextMethod(generic, object,...))

data.class <- function(x) {
    if (length(cl <- oldClass(x)))
	cl[1L]
    else {
	l <- length(dim(x))
        if (l == 2L) "matrix" else if(l) "array" else mode(x)
    }
}

