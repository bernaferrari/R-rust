# GNU's naresid lattice exactly — excluded rows pad back with NA at their
# positions exactly as the na.exclude lattice arranges.
.naresid.pad <- function(na.action, vals) {
    if (!is.null(na.action) && length(na.action)) {
        nfull <- length(vals) + length(na.action)
        padded <- rep(NA, nfull)
        keep_positions <- setdiff(seq_len(nfull), na.action)
        padded[keep_positions] <- vals
        # GNU's names lattice exactly — the positions answer the row
        # arrangement, omitted rows keeping their own positions exactly
        # as the model-frame rownames arrange.
        if (!is.null(names(vals))) {
            padded_names <- as.character(seq_len(nfull))
            padded_names[keep_positions] <- names(vals)
            names(padded) <- padded_names
        }
        return(padded)
    }
    vals
}
