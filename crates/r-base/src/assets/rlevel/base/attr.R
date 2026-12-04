## GNU's mostattributes<- exactly as base attr.R arranges — names, dim,
## and dimnames are validated against the object's existing length/dim
## lattice and only installed when coherent; all remaining attributes are
## installed wholesale first.
`mostattributes<-` <- function(x, value)
{
    if(length(value)) {
        if(!is.list(value)) stop("'value' must be a list")
        if(h.nam <- !is.na(inam <- match("names", names(value)))) {
            n1 <- value[[inam]]; value <- value[-inam] }
        if(h.dim <- !is.na(idin <- match("dim", names(value)))) {
            d1 <- value[[idin]]; value <- value[-idin] }
        if(h.dmn <- !is.na(idmn <- match("dimnames", names(value)))) {
            dn1 <- value[[idmn]]; value <- value[-idmn] }
        attributes(x) <- value
        dm <- attr(x, "dim")
        ## for list-like objects with a length() method, e.g. POSIXlt
        L <- length(if(is.list(x)) unclass(x) else x)
        ## Be careful to set dim before dimnames.
        if(h.dim && L == prod(d1)) attr(x, "dim") <- dm <- d1
        if(h.dmn && !is.null(dm)) {
            ddn <- lengths(dn1, use.names=FALSE)
            if( all((dm == ddn)[ddn > 0]) ) attr(x, "dimnames") <- dn1
        }
        ## don't set if it has 'dim' now
        if(h.nam && is.null(dm) && L == length(n1)) attr(x, "names") <- n1
    }
    x
}
