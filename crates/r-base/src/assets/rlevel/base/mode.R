# GNU's mode<- replacement preserving attributes without re-evaluating x.
`mode<-` <- function(x, value) {
    if (value == mode(x)) return(x)
    attrs <- attributes(x)
    out <- switch(value,
                  double = , real = , numeric = as.double(x),
                  integer = as.integer(x),
                  character = as.character(x),
                  logical = as.logical(x),
                  complex = as.complex(x),
                  raw = as.raw(x),
                  list = as.list(x),
                  expression = as.expression(x),
                  name = , symbol = as.symbol(x),
                  call = as.call(x),
                  eval(call(paste0("as.", value), quote(x))))
    if (!is.null(attrs)) {
        attributes(out) <- attrs
    }
    out
}
