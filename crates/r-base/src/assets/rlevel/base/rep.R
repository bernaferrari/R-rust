## GNU's rep.factor lattice exactly as base/rep.R arranges — the payload
## repeating through the default arrangement, class and levels re-wrapping
## exactly as GNU's structure() arranges. GNU reaches the default through
## NextMethod(); the port reads the same lattice directly since the
## primitive dispatch carries no NextMethod extent.
rep.factor <- function(x, ...)
{
    cl <- oldClass(x)
    lv <- levels(x)
    y <- rep(unclass(x), ...)
    structure(y, class = cl, levels = lv)
}
