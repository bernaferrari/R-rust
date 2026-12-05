# GNU's uniroot exactly — endpoint extension followed by Brent's zeroin2
# safeguarded interpolation arrangement. The port evaluates the same steps in
# R rather than through .External2(C_zeroin2): the callback lattice, iteration
# counts, endpoint tolerance, and init.it metadata are observable and therefore
# follow the C implementation statement-for-statement.
uniroot <- function(f, interval, ...,
                    lower = min(interval), upper = max(interval),
                    f.lower = f(lower, ...), f.upper = f(upper, ...),
                    extendInt = c("no", "yes", "downX", "upX"),
                    check.conv = FALSE,
                    tol = .Machine$double.eps^0.25, maxiter = 1000, trace = 0)
{
    if(!missing(interval) && length(interval) != 2L)
        stop("'interval' must be a vector of length 2")
    if(!is.numeric(lower) || !is.numeric(upper) || lower >= upper)
        stop("lower < upper  is not fulfilled")
    if(is.na(f.lower)) stop("f.lower = f(lower) is NA")
    if(is.na(f.upper)) stop("f.upper = f(upper) is NA")
    Sig <- switch(match.arg(extendInt),
                  "yes" = NULL,
                  "downX"= -1,
                  "no"   =  0,
                  "upX"  =  1,
                  stop("invalid 'extendInt'; please report"))
    ## protect against later   0 * Inf  |--> NaN  and Inf * -Inf.
    truncate <- function(x) pmax(pmin(x, .Machine$double.xmax),
                                 -.Machine$double.xmax)
    f.low. <- truncate(f.lower)
    f.upp. <- truncate(f.upper)
    doX <- (   is.null(Sig) && f.low. * f.upp. > 0 ||
            is.numeric(Sig) && (Sig*f.low. > 0 || Sig*f.upp. < 0))
    it <- NA_integer_
    if(doX) { ## extend the interval = [lower, upper]
        if(trace)
            cat(sprintf("search in [%g,%g]%s", lower, upper,
                        if(trace >= 2)"\n" else " ... "))
        Delta <- function(u) 0.01* pmax(1e-4, abs(u))
        it <- 0L
        ## Two cases:
        if(is.null(Sig)) {
            ## case 1) 'Sig' unspecified --> extend (lower, upper) at the same time
            delta <- Delta(c(lower,upper))
            while(isTRUE(f.lower*f.upper > 0) &&
                  any(iF <- is.finite(c(lower,upper)))) {
                if((it <- it + 1L) > maxiter)
                    stop(gettextf("no sign change found in %d iterations", it-1),
                         domain=NA)
                if(iF[1]) {
                    ol <- lower; of <- f.lower
                    if(is.na(f.lower <- f(lower <- lower - delta[1], ...))) {
                        lower <- ol; f.lower <- of; delta[1] <- delta[1]/4
                    }
                }
                if(iF[2]) {
                    ol <- upper; of <- f.upper
                    if(is.na(f.upper <- f(upper <- upper + delta[2], ...))) {
                        upper <- ol; f.upper <- of; delta[2] <- delta[2]/4
                    }
                }
                if(trace >= 2)
                    cat(sprintf(" .. modified lower,upper: (%15g,%15g)\n",
                                lower,upper))
                delta <- 2 * delta
            }
        } else {
            ## case 2) 'Sig' specified --> typically change only *one* of lower, upper
            ## make sure we have Sig*f(lower) <= 0 and Sig*f(upper) >= 0:
            delta <- Delta(lower)
            while(isTRUE(Sig*f.lower > 0)) {
                if((it <- it + 1L) > maxiter)
                    stop(gettextf("no sign change found in %d iterations", it-1),
                         domain=NA)
                f.lower <- f(lower <- lower - delta, ...)
                if(trace >= 2) cat(sprintf(" .. modified lower: %g\n", lower))
                delta <- 2 * delta
            }
            delta <- Delta(upper)
            while(isTRUE(Sig*f.upper < 0)) {
                if((it <- it + 1L) > maxiter)
                    stop(gettextf("no sign change found in %d iterations", it-1),
                         domain=NA)
                f.upper <- f(upper <- upper + delta, ...)
                if(trace >= 2) cat(sprintf(" .. modified upper: %g\n", upper))
                delta <- 2 * delta
            }
        }
        if(trace && trace < 2)
            cat(sprintf("extended to [%g, %g] in %d steps\n", lower, upper, it))
    }
    if(!isTRUE(sign(f.lower) * sign(f.upper) <= 0))
        stop(if(doX)
        "did not succeed extending the interval endpoints for f(lower) * f(upper) <= 0"
             else "f() values at end points not of opposite sign")
    if(doX && it) { # need update (at least one)
        f.low. <- truncate(f.lower)
        f.upp. <- truncate(f.upper)
    }

    ## R_zeroin2: a/b/c carry the best and bracketing approximations exactly
    ## as Brent's arrangement. `iterations` counts loop entries; GNU reports
    ## one less because the endpoint/initial state is iteration zero.
    ## Iteration callbacks pass through GNU's fcn2 replacement lattice: a
    ## non-finite result keeps its sign where possible so Brent's bracketing
    ## arithmetic remains finite. GNU's C_zeroin2 evaluates the callback
    ## through .External2 — a builtin context getCurrentCall skips — so its
    ## replacement warnings surface attributed to the uniroot invocation;
    ## inlining the replacement lattice here reproduces that attribution
    ## exactly since the warnings fire inside uniroot's own frame.
    a <- lower
    b <- upper
    c <- a
    fa <- f.low.
    fb <- f.upp.
    fc <- fa
    iterations <- 0L
    converged <- FALSE
    root <- b
    estim.prec <- abs(c - b)
    if(fa == 0) {
        root <- a
        estim.prec <- 0
        converged <- TRUE
    } else if(fb == 0) {
        root <- b
        estim.prec <- 0
        converged <- TRUE
    } else {
        remaining <- maxiter + 1
        while(remaining > 0) {
            remaining <- remaining - 1
            iterations <- iterations + 1L
            prev_step <- b - a
            if(abs(fc) < abs(fb)) {
                ## Swap data for b to be the best approximation. The apparent
                ## rotation is GNU's exact sequential assignment arrangement.
                a <- b; b <- c; c <- a
                fa <- fb; fb <- fc; fc <- fa
            }
            tol_act <- 2 * .Machine$double.eps * abs(b) + tol / 2
            new_step <- (c - b) / 2
            if(abs(new_step) <= tol_act || fb == 0) {
                root <- b
                estim.prec <- abs(c - b)
                converged <- TRUE
                break
            }
            if(abs(prev_step) >= tol_act && abs(fa) > abs(fb)) {
                cb <- c - b
                if(a == c) {
                    t1 <- fb / fa
                    p <- cb * t1
                    q <- 1 - t1
                } else {
                    q <- fa / fc
                    t1 <- fb / fc
                    t2 <- fb / fa
                    p <- t2 * (cb*q*(q-t1) - (b-a)*(t1-1))
                    q <- (q-1) * (t1-1) * (t2-1)
                }
                if(p > 0)
                    q <- -q
                else
                    p <- -p
                if(p < (0.75*cb*q - abs(tol_act*q)/2) &&
                   p < abs(prev_step*q/2))
                    new_step <- p / q
            }
            if(abs(new_step) < tol_act)
                new_step <- if(new_step > 0) tol_act else -tol_act
            a <- b
            fa <- fb
            b <- b + new_step
            fb <- {
                value <- f(b, ...)
                if(!is.numeric(value) || length(value) != 1L)
                    stop("invalid function value in 'zeroin'")
                if(anyNA(value)) {
                    warning(if(is.integer(value)) "NA replaced by maximum positive value"
                            else "NA/NaN replaced by maximum positive value")
                    .Machine$double.xmax
                } else if(!is.finite(value)) {
                    if(value < 0) {
                        warning("-Inf replaced by maximally negative value")
                        -.Machine$double.xmax
                    } else {
                        warning("Inf replaced by maximum positive value")
                        .Machine$double.xmax
                    }
                } else value
            }
            if((fb > 0 && fc > 0) || (fb < 0 && fc < 0)) {
                c <- a
                fc <- fa
            }
        }
    }
    iter <- if(converged) max(0L, iterations - 1L) else -1L
    if(iter < 0) {
        (if(check.conv) stop else warning)(
            sprintf(ngettext(maxiter,
                             "_NOT_ converged in %d iteration",
                             "_NOT_ converged in %d iterations"),
                    maxiter), domain = NA)
        iter <- maxiter
        root <- b
        estim.prec <- abs(c - b)
    }
    if(doX) iter <- iter + it else it <- NA_integer_
    list(root = root, f.root = f(root, ...),
         iter = iter, init.it = it, estim.prec = estim.prec)
}## uniroot()
