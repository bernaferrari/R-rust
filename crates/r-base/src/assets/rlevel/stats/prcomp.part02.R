# GNU's varimax exactly — Kaiser normalization with iterative SVD plane
## GNU's factanal lattice verbatim from src/library/stats/R/factanal.R —
## the MLE fit riding the genuine L-BFGS-B kernel, sortLoadings, the
## print methods and the rotation helpers exactly as upstream arranges.

.check_vars_numeric <- function(mf)
{
    ## we need to test just the columns which are actually used.
    mt <- attr(mf, "terms")
    mterms <- attr(mt, "factors")
    mterms <- rownames(mterms)[apply(mterms, 1L, function(x) any(x > 0L))]
    any(vapply(mterms,
               function(x) is.factor(mf[,x]) || !is.numeric(mf[,x]),
               NA))
}

