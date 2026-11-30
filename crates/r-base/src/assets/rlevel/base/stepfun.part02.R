# GNU's stepfun exactly — the step-function lattice with the knot
# arrangement.
stepfun <- function(x, y, ...) {
    xk <- x
    yv <- y
    f <- function(v) {
        out <- numeric(length(v))
        for (i in seq_along(v)) {
            idx <- 0
            for (k in seq_along(xk)) {
                if (v[i] >= xk[k]) idx <- k
            }
            out[i] <- yv[idx + 1]
        }
        out
    }
    attr(f, "x") <- xk
    attr(f, "y") <- yv
    attr(f, "knots") <- xk
    class(f) <- "stepfun"
    f
}
knots <- function(Fn, ...) {
    v <- attr(Fn, "x")
    if (is.null(v) && is.list(Fn)) v <- Fn$x
    v
}
summary.stepfun <- function(object, ...) invisible(object)


