# GNU psmirnov dispatcher; the exact branch uses the dynamic-programming
# recursions defined in ks.test.R. This file loads later in the stats manifest
# and therefore must not be shadowed by the former asymptotic placeholder.
psmirnov <- function(q, sizes, z=NULL,
                     alternative=c('two.sided','less','greater'),
                     exact=TRUE, simulate=FALSE, B=2000,
                     lower.tail=TRUE, log.p=FALSE) {
    alternative <- match.arg(alternative)
    if(!is.numeric(q)) stop("argument 'q' must be numeric")
    ret <- q
    ret[is.na(q)] <- NA_real_
    i2 <- q <= 0; i3 <- q > 1
    ret[!is.na(q) & i2] <- if(log.p) log(1-lower.tail) else 1-lower.tail
    ret[!is.na(q) & i3] <- if(log.p) log(as.numeric(lower.tail)) else as.numeric(lower.tail)
    IND <- which(!(is.na(q) | i2 | i3))
    if(!length(IND)) return(ret)
    if(length(sizes) != 2L) stop("argument 'sizes' must be a vector of length 2")
    if(exact && !simulate)
        ret[IND] <- .psmirnov_exact(q[IND], sizes, z, alternative, lower.tail, log.p)
    else if(simulate)
        stop('Monte Carlo smirnov simulation not yet in this port')
    else
        ret[IND] <- .psmirnov_asymp(q[IND], sizes, alternative, lower.tail, log.p)
    ret
}

