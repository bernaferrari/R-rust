# GNU's Kolmogorov-Smirnov two-sample lattice. The exact probability uses the
# Schroer-Trenkler/Viehmann dynamic-programming recursions transliterated from
# GNU src/library/stats/src/ks.c; this avoids the floating equality mistake
# fixed upstream by rounding q onto the 1/(m*n) lattice before testing paths.
.psmirnov_test <- function(q, r, s, two) {
    if(two) abs(r - s) >= q else (r - s) >= q
}

.psmirnov_exact_uniq <- function(q, m, n, two, lower) {
    md <- as.numeric(m); nd <- as.numeric(n)
    if(lower) {
        u <- c(1, rep(0, n))
        if(n >= 1) for(j in 1:n)
            u[j + 1] <- if(.psmirnov_test(q, 0, j/nd, two)) 0 else u[j]
        for(i in 1:m) {
            w <- i/(i+n)
            u[1] <- if(.psmirnov_test(q, i/md, 0, two)) 0 else w*u[1]
            for(j in 1:n)
                u[j+1] <- if(.psmirnov_test(q, i/md, j/nd, two)) 0 else w*u[j+1] + u[j]
        }
        u[n+1]
    } else {
        u <- rep(0, n+1)
        if(n >= 1) for(j in 1:n)
            u[j+1] <- if(.psmirnov_test(q, 0, j/nd, two)) 1 else u[j]
        for(i in 1:m) {
            if(.psmirnov_test(q, i/md, 0, two)) u[1] <- 1
            for(j in 1:n) {
                if(.psmirnov_test(q, i/md, j/nd, two)) u[j+1] <- 1
                else {
                    v <- i/(i+j); w <- j/(i+j)
                    u[j+1] <- v*u[j+1] + w*u[j]
                }
            }
        }
        u[n+1]
    }
}

.psmirnov_exact_ties <- function(q, m, n, z, two, lower) {
    md <- as.numeric(m); nd <- as.numeric(n)
    hit <- function(i,j) .psmirnov_test(q, i/md, j/nd, two) && z[i+j+1] != 0
    if(lower) {
        u <- c(1, rep(0, n))
        if(n >= 1) for(j in 1:n) u[j+1] <- if(hit(0,j)) 0 else u[j]
        for(i in 1:m) {
            w <- i/(i+n)
            u[1] <- if(hit(i,0)) 0 else w*u[1]
            for(j in 1:n) u[j+1] <- if(hit(i,j)) 0 else w*u[j+1] + u[j]
        }
        u[n+1]
    } else {
        u <- rep(0, n+1)
        if(n >= 1) for(j in 1:n) u[j+1] <- if(hit(0,j)) 1 else u[j]
        for(i in 1:m) {
            if(hit(i,0)) u[1] <- 1
            for(j in 1:n) {
                if(hit(i,j)) u[j+1] <- 1
                else {
                    v <- i/(i+j); w <- j/(i+j)
                    u[j+1] <- v*u[j+1] + w*u[j]
                }
            }
        }
        u[n+1]
    }
}

.psmirnov_exact <- function(q, sizes, z=NULL,
                            alternative=c('two.sided','less','greater'),
                            lower.tail=TRUE, log.p=FALSE) {
    alternative <- match.arg(alternative)
    m <- floor(sizes[1]); n <- floor(sizes[2])
    if(alternative == 'less') { tmp <- m; m <- n; n <- tmp }
    two <- alternative == 'two.sided'
    if(!is.null(z)) {
        dz <- diff(sort(z)) != 0
        z <- if(any(dz)) as.integer(c(0L, dz, 1L)) else NULL
    }
    ans <- vapply(q, function(qq) {
        qq <- (0.5 + floor(qq * as.numeric(m) * as.numeric(n) - 1e-7)) /
              (as.numeric(m) * as.numeric(n))
        if(is.null(z)) .psmirnov_exact_uniq(qq, m, n, two, lower.tail)
        else .psmirnov_exact_ties(qq, m, n, z, two, lower.tail)
    }, numeric(1))
    if(log.p) log(ans) else ans
}

.kolmogorov_two_limit <- function(x, lower=TRUE, tol=1e-6) {
    vapply(x, function(xx) {
        if(xx <= 0) return(if(lower) 0 else 1)
        if(xx < 1) {
            kmax <- as.integer(sqrt(2 - log(tol)))
            z <- -(pi/2 * pi/4)/(xx*xx)
            ss <- 0
            for(k in seq(1, kmax-1, by=2)) ss <- ss + exp(k*k*z - log(xx))
            p <- ss * sqrt(2*pi)
            if(lower) p else 1-p
        } else {
            z <- -2*xx*xx; ss <- -1
            if(lower) { k <- 1; old <- 0; new <- 1 }
            else { k <- 2; old <- 0; new <- 2*exp(z) }
            while(abs(old-new) > tol) {
                old <- new
                new <- new + 2*ss*exp(z*k*k)
                ss <- -ss; k <- k+1
            }
            new
        }
    }, numeric(1))
}

.psmirnov_asymp <- function(q, sizes, alternative, lower.tail=TRUE, log.p=FALSE) {
    two <- alternative == 'two.sided'
    n <- prod(sizes)/sum(sizes)
    if(two) {
        ret <- .kolmogorov_two_limit(sqrt(n)*q, lower.tail)
        if(log.p) log(ret) else ret
    } else {
        ret <- -expm1(-2*n*q*q)
        if(log.p) { if(lower.tail) log(ret) else log1p(-ret) }
        else if(lower.tail) ret else 1-ret
    }
}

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

ks.test <- function(x, y, ..., alternative=c('two.sided','less','greater'),
                    exact=NULL, simulate.p.value=FALSE, B=2000) {
    alternative <- match.arg(alternative)
    DNAME <- deparse1(substitute(x))
    x <- x[!is.na(x)]
    n <- length(x)
    if(n < 1L) stop("not enough 'x' data")
    if(is.ordered(y)) y <- unclass(y)
    if(is.numeric(y)) {
        args <- list(...)
        if(length(args) > 0L)
            warning('Parameter(s) ', paste(names(args), collapse=', '), ' ignored')
        DNAME <- paste(DNAME, 'and', deparse1(substitute(y)))
        y <- y[!is.na(y)]
        n.x <- as.double(n); n.y <- length(y)
        if(n.y < 1L) stop("not enough 'y' data")
        if(is.null(exact)) exact <- (n.x * n.y < 10000)
        if(simulate.p.value) stop('Monte Carlo smirnov simulation not yet in this port')
        METHOD <- paste(c('Asymptotic','Exact')[exact + 1L],
                        'two-sample Kolmogorov-Smirnov test')
        TIES <- FALSE
        w <- c(x,y)
        z <- cumsum(ifelse(order(w) <= n.x, 1/n.x, -1/n.y))
        if(length(unique(w)) < n.x + n.y) {
            z <- z[c(which(diff(sort(w)) != 0), n.x+n.y)]
            TIES <- TRUE
            if(!exact) warning('p-value will be approximate in the presence of ties')
        }
        STATISTIC <- switch(alternative,
                            'two.sided'=max(abs(z)), 'greater'=max(z), 'less'=-min(z))
        PVAL <- psmirnov(STATISTIC, sizes=c(n.x,n.y), z=if(TIES) w,
                         alternative=alternative, exact=exact,
                         simulate=FALSE, B=B, lower.tail=FALSE)
    } else {
        if(is.character(y)) y <- get(y, mode='function', envir=parent.frame())
        if(!is.function(y)) stop("'y' must be numeric or a function or a string naming a valid function")
        TIES <- length(unique(x)) < n
        if(TIES) warning('ties should not be present for the one-sample Kolmogorov-Smirnov test')
        if(is.null(exact)) exact <- (n < 100) && !TIES
        METHOD <- paste(c('Asymptotic','Exact')[exact + 1L],
                        'one-sample Kolmogorov-Smirnov test')
        xs <- y(sort(x), ...) - (0:(n-1))/n
        STATISTIC <- switch(alternative,
                            'two.sided'=max(c(xs, 1/n-xs)),
                            'greater'=max(1/n-xs), 'less'=max(xs))
        ## The one-sided Birnbaum-Tingey exact probability is GNU's pure-R
        ## branch. GNU's two-sided exact branch is a compiled matrix power;
        ## use the asymptotic limit there rather than omitting the test.
        if(alternative != 'two.sided' && exact) {
            q <- STATISTIC
            j <- seq.int(from=0, to=floor(n*(1-q)))
            PVAL <- q * sum(exp(lchoose(n,j) + (n-j)*log(1-q-j/n) +
                                (j-1)*log(q+j/n)))
        } else if(alternative == 'two.sided') {
            PVAL <- .kolmogorov_two_limit(sqrt(n)*STATISTIC, FALSE)
        } else {
            PVAL <- exp(-2*n*STATISTIC^2)
        }
    }
    names(STATISTIC) <- switch(alternative,
                               'two.sided'='D', 'greater'='D^+', 'less'='D^-')
    nm_alternative <- switch(alternative,
        'two.sided'='two-sided',
        'less'=if(is.numeric(y)) 'the CDF of x lies below that of y' else 'the CDF of x lies below the null hypothesis',
        'greater'=if(is.numeric(y)) 'the CDF of x lies above that of y' else 'the CDF of x lies above the null hypothesis')
    PVAL <- min(1, max(0, PVAL))
    structure(list(statistic=STATISTIC, p.value=PVAL, alternative=nm_alternative,
                   method=METHOD, data.name=DNAME, exact=exact),
              class=c('ks.test','htest'))
}
