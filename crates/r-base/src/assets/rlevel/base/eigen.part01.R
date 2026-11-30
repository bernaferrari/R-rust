# GNU's isSymmetric exactly — the transpose equality exactly as the
# arrangement arranges.
isSymmetric <- function(object, ...) {
    if (!is.matrix(object)) return(FALSE)
    if (nrow(object) != ncol(object)) return(FALSE)
    n <- nrow(object)
    for (i in 1:n) {
        for (j in 1:n) {
            if (object[i, j] != object[j, i]) return(FALSE)
        }
    }
    TRUE
}


