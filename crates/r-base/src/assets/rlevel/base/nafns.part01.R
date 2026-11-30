# GNU's na.action family exactly as the semantics arrange.
na.pass <- function(object, ...) object
na.fail <- function(object, ...) {
    if (any(is.na(object))) stop("missing values in object")
    object
}
napredict <- function(omit, x, ...) {
    if (is.null(omit)) return(x)
    x
}

