makepredictcall <- function(var, call) UseMethod("makepredictcall")
makepredictcall.default <- function(var, call) {
    if (is.call(call) && identical(call[[1L]], as.name("scale"))) {
        args <- as.list(call)
        if (!is.null(z <- attr(var, "scaled:center"))) args$center <- z
        if (!is.null(z <- attr(var, "scaled:scale"))) args$scale <- z
        call <- as.call(args)
    }
    call
}


