## GNU's ave exactly as stats/R/ave.R arranges — the interaction-grouped
## split-apply-replacement lattice, groupers recycling to x's length
## exactly as split's factor arrangement arranges.
ave <- function(x, ..., FUN = mean)
{
    if(missing(...))
	x[] <- FUN(x)
    else {
	g <- interaction(..., drop = TRUE)
	split(x, g) <- lapply(split(x, g), FUN)
    }
    x
}
