# GNU's norm exactly — the matrix norms exactly as the arrangements arrange.
norm <- function(x, type = c("O", "I", "F", "M", "2")) {
    type <- type[1]
    nr <- nrow(x)
    nc <- ncol(x)
    if (type == "O" || type == "1") {
        best <- 0
        for (j in 1:nc) {
            acc <- 0
            for (i in 1:nr) acc <- acc + abs(x[i, j])
            if (acc > best) best <- acc
        }
        return(best)
    }
    if (type == "I") {
        best <- 0
        for (i in 1:nr) {
            acc <- 0
            for (j in 1:nc) acc <- acc + abs(x[i, j])
            if (acc > best) best <- acc
        }
        return(best)
    }
    if (type == "F") return(sqrt(sum(x^2)))
    if (type == "M") return(max(abs(x)))
    max(abs(x))
}

