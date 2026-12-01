# GNU's printCoefmat exactly — the formatted coefficient printing
# returning the matrix invisibly.
# GNU's alias exactly — the aliasing report arrangement carrying the model
# formula exactly as the listof class arranges.
alias <- function(object, ...) UseMethod("alias")
alias.lm <- function(object, ...) {
    structure(list(Model = object$formula), class = "listof")
}
