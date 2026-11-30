# GNU's contr.helmert exactly — column j carries -1 through the first j
# rows, j in row j+1, zero elsewhere.
contr.helmert <- function(n, contrasts = TRUE) {
    nc <- if (contrasts) n - 1 else n
    cont <- matrix(0, n, n - 1)
    for (i in 1:(n - 1)) {
        if (i > 1) cont[1:i, i] <- -1 else cont[1, i] <- -1
        cont[i + 1, i] <- i
    }
    rownames(cont) <- as.character(1:n)
    cont
}
# GNU's contr.SAS exactly — the treatment contrast dropping the last level.
contr.SAS <- function(n, contrasts = TRUE) {
    cont <- matrix(0, n, n - 1)
    for (i in 1:(n - 1)) cont[i, i] <- 1
    rownames(cont) <- as.character(1:n)
    colnames(cont) <- as.character(1:(n - 1))
    cont
}
