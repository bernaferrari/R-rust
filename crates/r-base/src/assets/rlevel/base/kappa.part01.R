norm <- function(x, type = c("O", "I", "F", "M", "2")) {
    if (identical(type, "2")) {
        if (!length(x)) return(0)
        if (anyNA(x)) return(NA_real_)
        return(svd(x, nu = 0L, nv = 0L)$d[1L])
    }
    if (!is.numeric(x) && !is.logical(x) && !is.complex(x))
        stop(sprintf("invalid 'x': type \"%s\"", typeof(x)))
    if (!is.matrix(x)) stop("'A' must be a numeric matrix")
    type <- toupper(substr(type[1L], 1L, 1L))
    if (!type %in% c("M", "1", "O", "I", "F", "E"))
        stop(sprintf("argument type[1]='%s' must be one of 'M','1','O','I','F' or 'E'", type))
    if (!length(x)) return(0)
    a <- abs(x)
    if (type == "M") return(max(a))
    if (type == "I") return(max(rowSums(a)))
    if (type == "O" || type == "1") return(max(colSums(a)))
    # Scale first so squaring cannot overflow or underflow the entire sum.
    scale <- max(a)
    if (!is.finite(scale) || scale == 0) return(scale)
    scale * sqrt(sum((a / scale)^2))
}
