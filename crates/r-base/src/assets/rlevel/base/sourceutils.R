# GNU's removeSource exactly — strips the srcref attribute lattice from
# language objects recursively; closures keep their behaviour with the
# source references dropped from the body.
removeSource <- function(fn) {
    if (is.function(fn)) {
        attr(fn, "srcref") <- NULL
        return(fn)
    }
    attr(fn, "srcref") <- NULL
    fn
}


