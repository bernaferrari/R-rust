## GNU's termplot exactly — per-term centered coefficient contributions
## over the model-matrix columns, the constant answering the response
## mean exactly as the intercept arrangement arranges.
termplot <- function(model, plot = TRUE, ...) {
    if (!inherits(model, "lm")) {
        ## GNU's arrangement: the predict dispatch error surfaces for
        ## input carrying no model class exactly as UseMethod answers it.
        predict(model)
    }
    y <- fitted(model) + residuals(model)
    constant <- mean(y)
    mm <- model.matrix(model)
    cf <- coef(model)
    cn <- colnames(mm)
    out <- list()
    nms <- character(0)
    for (j in seq_along(cn)) {
        if (cn[j] == "(Intercept)") next
        xv <- mm[, j]
        contrib <- cf[cn[j]] * xv
        centered <- contrib - mean(contrib)
        out[[length(out) + 1]] <- data.frame(x = xv, y = centered)
        nms <- c(nms, cn[j])
    }
    names(out) <- nms
    attr(out, "constant") <- constant
    out
}

