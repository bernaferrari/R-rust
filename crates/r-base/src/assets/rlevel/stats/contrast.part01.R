# GNU's contr.helmert exactly — column j carries -1 through the first j
# rows, j in row j+1, zero elsewhere.
contr.helmert <- function(n, contrasts = TRUE, sparse = FALSE) {
    if (length(n) <= 1L) {
        if (is.numeric(n) && length(n) == 1L && n > 1L)
            levels <- as.character(seq_len(n))
        else stop("not enough degrees of freedom to define contrasts")
    } else {
        levels <- as.character(n)
    }
    lenglev <- length(levels)
    if (contrasts) {
        cont <- matrix(0, lenglev, lenglev - 1L)
        for (i in seq_len(lenglev - 1L)) {
            cont[seq_len(i), i] <- -1
            cont[i + 1L, i] <- i
        }
        rownames(cont) <- levels
        cont
    } else {
        cont <- diag(lenglev)
        dimnames(cont) <- list(levels, levels)
        cont
    }
}
# GNU's contr.SAS exactly — the treatment contrast dropping the last level.
contr.SAS <- function(n, contrasts = TRUE, sparse = FALSE) {
    if (length(n) <= 1L) {
        if (is.numeric(n) && length(n) == 1L && n > 1L)
            levels <- as.character(seq_len(n))
        else stop("not enough degrees of freedom to define contrasts")
    } else {
        levels <- as.character(n)
    }
    lenglev <- length(levels)
    if (contrasts) {
        cont <- diag(lenglev)[, seq_len(lenglev - 1L), drop = FALSE]
        dimnames(cont) <- list(levels, levels[seq_len(lenglev - 1L)])
        cont
    } else {
        cont <- diag(lenglev)
        dimnames(cont) <- list(levels, levels)
        cont
    }
}
