# Retain the primitive implementations for the corresponding methods
# before installing their S3 generics.
t.default <- t
t <- function(x) UseMethod("t")
solve.default <- solve
solve <- function(a, b, ...) UseMethod("solve")
merge.data.frame <- merge
merge <- function(x, y, ...) UseMethod("merge")

duplicated.POSIXlt <- function(x, incomparables = FALSE, ...)
    duplicated(as.POSIXct(x), incomparables, ...)
unique.POSIXlt <- function(x, incomparables = FALSE, ...)
    x[!duplicated(x, incomparables, ...)]
t.data.frame <- function(x) t(as.matrix(x))
merge.default <- function(x, y, ...) merge(as.data.frame(x), as.data.frame(y), ...)
xtfrm.data.frame <- function(x) stop("cannot xtfrm data frames")
rep.difftime <- function(x, ...) .difftime(rep(unclass(x), ...), attr(x, "units"), oldClass(x))
solve.qr <- function(a, b, ...) {
    if (!inherits(a, "qr")) stop('this is the "qr" method for the generic function solve()')
    nc <- ncol(a$qr)
    nr <- nrow(a$qr)
    if (a$rank != min(nc, nr)) stop("singular matrix 'a' in 'solve'")
    if (missing(b)) {
        if (nc != nr) stop("only square matrices can be inverted")
        b <- diag(1, nc)
    }
    res <- qr.coef(a, b)
    res[is.na(res)] <- 0
    res
}

chooseOpsMethod <- function(x, y, mx, my, cl, reverse) UseMethod("chooseOpsMethod")
chooseOpsMethod.default <- function(x, y, mx, my, cl, reverse) FALSE
levels.default <- function(x) attr(x, "levels")
dim.data.frame <- function(x) c(.row_names_info(x, 2L), length(x))

.rangeNum <- function(..., na.rm, finite, isNumeric) {
    x <- c(..., recursive = TRUE)
    if (isNumeric(x)) {
        if (finite)
            x <- x[is.finite(x)]
        else if (na.rm)
            x <- x[!is.na(x)]
        c(min(x), max(x))
    } else {
        if (finite)
            na.rm <- TRUE
        c(min(x, na.rm = na.rm), max(x, na.rm = na.rm))
    }
}

range.default <- function(..., na.rm = FALSE, finite = FALSE)
    .rangeNum(..., na.rm = na.rm, finite = finite, isNumeric = is.numeric)
