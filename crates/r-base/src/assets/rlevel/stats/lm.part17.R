# GNU's model.matrix.lm exactly — the method dispatch exactly as the
# arrangement arranges.
model.matrix.lm <- function(object, ...) {
    if (!is.null(object$x.matrix)) object$x.matrix else model.matrix(object$formula, ...)
}

