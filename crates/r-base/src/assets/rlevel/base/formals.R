`body<-` <- function (fun, envir = environment(fun), value) {
    if(!is.function(fun)) warning("'fun' is not a function") # TODO[2017]: stop()
    if (is.expression(value)) {
        if (length(value) > 1L)
            warning("using the first element of 'value' of type \"expression\"")
        value <- value[[1L]]
    }
    as.function(c(formals(fun),
                  if(is.null(value) || is.atomic(value) || is.list(value)) list(value) else value),
                envir)
}

`formals<-` <- function (fun, envir = environment(fun), value)
{
    if(!is.function(fun)) warning("'fun' is not a function") # TODO[2017]: stop()
    bd <- body(fun)
    as.function(c(value,
                  ## is.null(.)  || is.atomic(.) checking for _constant_ :
                  if(is.null(bd) || is.atomic(bd) || is.list(bd)) list(bd) else bd),
                envir)
}

as.function <- function(x, ...) UseMethod("as.function")
as.function.default <- function(x, envir = parent.frame(), ...)
    if (is.function(x)) x else .Internal(as.function.default(x, envir))
