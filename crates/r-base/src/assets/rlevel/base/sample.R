# GNU's sample lattice verbatim — the wrapper answering x-extraction
# through sample.int exactly as the oracle composes it, error
# attribution surfacing the sample.int invocation verbatim.
sample <- function(x, size, replace = FALSE, prob = NULL)
{
    if(length(x) == 1L && is.numeric(x) && is.finite(x) && x >= 1) {
	if(missing(size)) size <- x
	sample.int(x, size, replace, prob)
    } else {
	if(missing(size)) size <- length(x)
	x[sample.int(length(x), size, replace, prob)]
    }
}

sample.int  <- function(n, size = n, replace = FALSE, prob = NULL,
                        useHash = (n > 1e7 && !replace && is.null(prob) && size <= n/2))
{
    stopifnot(length(n) == 1L) # rest of the checks are at C level.
    if (useHash) {
        ## will work with size > n/2 but may be slow.
        stopifnot(is.null(prob), !replace)
        .Internal(sample2(n, size))
    } else .Internal(sample(n, size, replace, prob))
}
