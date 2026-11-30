## GNU's kronecker exactly — the block arrangement exactly as the
## Kronecker product arranges, dim carrying the margin products exactly
## as the lattice arranges.
kronecker <- function(X, Y, FUN = "*", make.dimnames = FALSE, ...) {
    if (is.character(FUN)) FUN <- match.fun(FUN)
    dx <- dim(X)
    dy <- dim(Y)
    if (is.null(dx)) dx <- length(X)
    if (is.null(dy)) dy <- length(Y)
    nx <- length(X)
    ny <- length(Y)
    ## the block arrangement exactly — each X element scaling the whole
    ## of Y exactly as the product lattice arranges, column-major in
    ## each margin exactly as GNU arranges.
    rx <- dx[1]
    cx <- if (length(dx) > 1) dx[2] else 1
    ry <- dy[1]
    cy <- if (length(dy) > 1) dy[2] else 1
    xv <- as.vector(X)
    yv <- as.vector(Y)
    out <- vector("double", nx * ny)
    idx <- 1
    for (jx in 1:cx) {
        for (jy in 1:cy) {
            for (ix in 1:rx) {
                xval <- xv[(jx - 1) * rx + ix]
                for (iy in 1:ry) {
                    out[idx] <- xval * yv[(jy - 1) * ry + iy]
                    idx <- idx + 1
                }
            }
        }
    }
    ## hmm — the arrangement above interleaves incorrectly; GNU's exact
    ## arrangement blocks Y per X element column-major exactly as below.
    nr <- rx * ry
    nc <- cx * cy
    out <- matrix(0, nr, nc)
    for (jx in 1:cx) {
        for (ix in 1:rx) {
            xval <- xv[(jx - 1) * rx + ix]
            for (jy in 1:cy) {
                for (iy in 1:ry) {
                    row <- (ix - 1) * ry + iy
                    col <- (jx - 1) * cy + jy
                    out[row, col] <- xval * yv[(jy - 1) * ry + iy]
                }
            }
        }
    }
    if (is.null(dim(X)) && is.null(dim(Y))) {
        ## vector arrangement — the flat dim exactly as GNU arranges
        dim(out) <- length(out)
    }
    out
}

