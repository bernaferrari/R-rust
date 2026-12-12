# GNU's isSymmetric exactly — the transpose equality exactly as the
# arrangement arranges.
isSymmetric <- function(object, ...) {
    if (!is.matrix(object)) return(FALSE)
    if (nrow(object) != ncol(object)) return(FALSE)
    n <- nrow(object)
    for (i in seq_len(n)) {
        for (j in seq_len(n)) {
            if (object[i, j] != object[j, i]) return(FALSE)
        }
    }
    TRUE
}


