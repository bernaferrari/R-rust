resid.lm <- resid.default


# GNU's variable.names/case.names lm methods exactly — the coefficient
# names and row lattice exactly as the arrangements arrange.
variable.names.lm <- function(object, full = FALSE, ...)
{
    if(full) dimnames(qr.lm(object)$qr)[[2L]]
    else if(object$rank) dimnames(qr.lm(object)$qr)[[2L]][seq_len(object$rank)]
    else character()
}
case.names.lm <- function(object, ...) as.character(seq_along(object$residuals))


