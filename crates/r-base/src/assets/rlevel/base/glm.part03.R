# GNU's residuals.glm exactly — the response residuals exactly as the
# deviation lattice arranges.
residuals.glm <- function(object, type = c("deviance", "pearson", "working", "response", "partial"), ...) {
    res <- if (!is.null(object$residuals)) object$residuals else object$y - object$fitted.values
    # GNU's naresid arrangement exactly — excluded rows pad back with NA
    # at their positions exactly as the na.exclude lattice arranges.
    if (!is.null(object$na.action) && length(object$na.action)) {
        nfull <- length(res) + length(object$na.action)
        padded <- rep(NA, nfull)
        padded[setdiff(seq_len(nfull), object$na.action)] <- res
        return(padded)
    }
    res
}


