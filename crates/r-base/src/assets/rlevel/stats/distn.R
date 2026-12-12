# GNU's signrank and Wilcoxon quantile wrappers ride the registered
# nmath kernels exactly as the package-native arrangement does.
qsignrank <- function(p, n, lower.tail = TRUE, log.p = FALSE)
    .Call(C_qsignrank, p, n, lower.tail, log.p)

qwilcox <- function(p, m, n, lower.tail = TRUE, log.p = FALSE)
    .Call(C_qwilcox, p, m, n, lower.tail, log.p)

dmultinom <- function(x, size = NULL, prob, log = FALSE)
{
    K <- length(prob)
    if(length(x) != K) stop("x[] and prob[] must be equal length vectors.")
    if(any(!is.finite(prob)) || any(prob < 0) || (s <- sum(prob)) == 0)
	stop("probabilities must be finite, non-negative and not all 0")
    prob <- prob / s

    x <- as.integer(x + 0.5)
    if(any(x < 0)) stop("'x' must be non-negative")
    N <- sum(x)
    if(is.null(size)) size <- N
    else if (size != N) stop("size != sum(x), i.e. one is wrong")

    i0 <- prob == 0
    if(any(i0)) {
	if(any(x[i0] != 0))
            ##  prob[j] ==0 and x[j] > 0 ==>  "impossible" => P = 0
	    return(if(log)-Inf else 0)
	## otherwise : 'all is fine': prob[j]= 0 = x[j] ==> drop j and continue
	if(all(i0)) return(if(log)0 else 1)
	## else
	x <- x[!i0]
	prob <- prob[!i0]
    }
    r <- lgamma(size+1) + sum(x*log(prob) - lgamma(x+1))
    if(log) r else exp(r)
}

# GNU stats::r<dist> closure wrappers with exact formals (matching
# src/library/stats/R/distn.R) so formals(stats::r*) and do.call()
# introspection match GNU R while delegating to the registered kernels
# and preserving the user-facing call on warnings and errors.
local({
    ns <- parent.env(environment())
    wrap_call <- function(expr, sc) {
        tryCatch(
            withCallingHandlers(
                expr,
                warning = function(w) {
                    cc <- conditionCall(w)
                    if (is.call(cc) && identical(cc[[1L]], as.symbol("fn"))) {
                        warning(simpleWarning(conditionMessage(w), call = sc))
                        invokeRestart("muffleWarning")
                    }
                }
            ),
            error = function(e) {
                cc <- conditionCall(e)
                if (is.call(cc) && identical(cc[[1L]], as.symbol("fn"))) {
                    stop(simpleError(conditionMessage(e), call = sc))
                }
                stop(e)
            }
        )
    }

    ns$rbinom <- local({ fn <- ns$rbinom; function(n, size, prob) wrap_call(fn(n, size, prob), sys.call()) })
    ns$rgeom <- local({ fn <- ns$rgeom; function(n, prob) wrap_call(fn(n, prob), sys.call()) })
    ns$rhyper <- local({ fn <- ns$rhyper; function(nn, m, n, k) wrap_call(fn(nn, m, n, k), sys.call()) })
    ns$rnbinom <- local({
        fn <- ns$rnbinom
        function(n, size, prob, mu) {
            sc <- sys.call()
            if (!missing(mu)) {
                if (!missing(prob)) stop("'prob' and 'mu' both specified")
                wrap_call(fn(n, size, mu = mu), sc)
            } else {
                wrap_call(fn(n, size, prob = prob), sc)
            }
        }
    })
    ns$rpois <- local({ fn <- ns$rpois; function(n, lambda) wrap_call(fn(n, lambda), sys.call()) })
    ns$rbeta <- local({
        fn <- ns$rbeta
        function(n, shape1, shape2, ncp = 0) {
            sc <- sys.call()
            if (missing(ncp)) wrap_call(fn(n, shape1, shape2), sc)
            else wrap_call(fn(n, shape1, shape2, ncp = ncp), sc)
        }
    })
    ns$rcauchy <- local({ fn <- ns$rcauchy; function(n, location = 0, scale = 1) wrap_call(fn(n, location, scale), sys.call()) })
    ns$rchisq <- local({
        fn <- ns$rchisq
        function(n, df, ncp = 0) {
            sc <- sys.call()
            if (missing(ncp)) wrap_call(fn(n, df), sc)
            else wrap_call(fn(n, df, ncp = ncp), sc)
        }
    })
    ns$rexp <- local({ fn <- ns$rexp; function(n, rate = 1) wrap_call(fn(n, rate), sys.call()) })
    ns$rf <- local({
        fn <- ns$rf
        function(n, df1, df2, ncp) {
            sc <- sys.call()
            if (missing(ncp)) wrap_call(fn(n, df1, df2), sc)
            else wrap_call(fn(n, df1, df2, ncp = ncp), sc)
        }
    })
    ns$rgamma <- local({
        fn <- ns$rgamma
        function(n, shape, rate = 1, scale = 1/rate) {
            sc <- sys.call()
            if (!missing(rate) && !missing(scale)) {
                if (abs(rate * scale - 1) < 1e-15)
                    warning("specify 'rate' or 'scale' but not both")
                else
                    stop("specify 'rate' or 'scale' but not both")
            }
            wrap_call(fn(n, shape, scale = scale), sc)
        }
    })
    ns$rlnorm <- local({ fn <- ns$rlnorm; function(n, meanlog = 0, sdlog = 1) wrap_call(fn(n, meanlog, sdlog), sys.call()) })
    ns$rlogis <- local({ fn <- ns$rlogis; function(n, location = 0, scale = 1) wrap_call(fn(n, location, scale), sys.call()) })
    ns$rnorm <- local({ fn <- ns$rnorm; function(n, mean = 0, sd = 1) wrap_call(fn(n, mean, sd), sys.call()) })
    ns$rt <- local({
        fn <- ns$rt
        function(n, df, ncp) {
            sc <- sys.call()
            if (missing(ncp)) wrap_call(fn(n, df), sc)
            else wrap_call(fn(n, df, ncp = ncp), sc)
        }
    })
    ns$runif <- local({ fn <- ns$runif; function(n, min = 0, max = 1) wrap_call(fn(n, min, max), sys.call()) })
    ns$rweibull <- local({ fn <- ns$rweibull; function(n, shape, scale = 1) wrap_call(fn(n, shape, scale), sys.call()) })
})

dhyper <- function(x, m, n, k, log = FALSE)
    .Call(C_dhyper, x, m, n, k, log)
phyper <- function(q, m, n, k, lower.tail = TRUE, log.p = FALSE)
    .Call(C_phyper, q, m, n, k, lower.tail, log.p)
qhyper <- function(p, m, n, k, lower.tail = TRUE, log.p = FALSE)
    .Call(C_qhyper, p, m, n, k, lower.tail, log.p)
