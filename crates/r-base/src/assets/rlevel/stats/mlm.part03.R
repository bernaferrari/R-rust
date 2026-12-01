# GNU's estVar exactly — the scaled covariance estimate.
estVar <- function(object, ...) UseMethod("estVar")
estVar.SSD <- function(object, ...) object$SSD / object$df

# GNU's SSD exactly — the residual crossproduct lattice.
SSD <- function(object, ...) UseMethod("SSD")
SSD.mlm <- function(object, ...) {
    r <- residuals(object)
    structure(list(SSD = crossprod(r), df = object$df.residual),
              class = "SSD")
}


