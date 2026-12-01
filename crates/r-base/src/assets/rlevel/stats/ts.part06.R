# GNU's hasTsp exactly — the tsp probe carrying the default tsp attribute
# exactly as the arrangement arranges.
hasTsp <- function(x) {
    sp <- attr(x, "tsp")
    if (is.null(sp)) sp <- c(1, length(x), 1)
    out <- !is.null(attr(x, "tsp"))
    attr(out, "tsp") <- sp
    out
}


