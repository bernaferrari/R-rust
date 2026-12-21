#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn nbinom_mu_kernels_preserve_tail_precision_and_poisson_limits() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"
mu <- 20
d <- dnbinom(17, mu = mu, size = 1e11 * 2^(1:10)) - dpois(17, lambda = mu)
stopifnot(d < 0, diff(d) > 0, d[1] < 1e-10)

mu2 <- sort(outer(1:7, 10^c(0:10, 50 * (1:6))))
NB <- dnbinom(5, size = 1e305, mu = mu2, log = TRUE)
P  <- dpois(5, mu2, log = TRUE)
rErr <- function(approx, true) ifelse(abs(true) >= 1e-30, 1 - approx / true, true - approx)
stopifnot(abs(rErr(NB, P)) < 9 * .Machine$double.eps)

L <- 1e308
x <- c(0:3, 1e10, 1e100, L, Inf)
stopifnot(all.equal(dnbinom(x, mu = 5, size = Inf), dpois(x, 5)))
stopifnot(all.equal(pnbinom(x, mu = 5, size = Inf), ppois(x, 5)))
pp <- (0:16) / 16
stopifnot(qnbinom(pp, mu = 5, size = Inf) == qpois(pp, 5))
set.seed(1); n_inf <- rnbinom(32, mu = 5, size = Inf)
set.seed(1); n_lrg <- rnbinom(32, mu = 5, size = L)
stopifnot(identical(n_inf, n_lrg))

qi <- 0:16
for (N in c(10^c(-300, -100, -20, -2, 2, 8), 9.1e15, 10^c(20, 100, 300))) {
    pbi <- pnbinom(qi, size = N, mu = 1)
    stopifnot(pbi == 1 | qi == qnbinom(pbi, size = N, mu = 1))
}

M <- .Machine$double.xmax
x_big <- M * 2^seq(-4, 0, by = 1/8)
for (sz in c(Inf, M, M / 2, M / 8)) {
    stopifnot(dnbinom(x_big, prob = 0.999, size = sz) == 0)
    stopifnot(dnbinom(x_big, mu = 5, size = sz) == 0)
}
cat("ok\n")
"#,
        )
        .expect("nbinom_mu probe");
    assert_eq!(output, "ok\n");
}

#[test]
fn logistic_log_tails_and_rmultinom_match_gnu() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"
x <- c(10:80, 80 + 5 * (1:24), 200 + 20 * (1:25))
stopifnot(isTRUE(all.equal(x, qlogis(plogis(x, log.p = TRUE), log.p = TRUE), tolerance = 64 * .Machine$double.eps)))
x2 <- c(x, seq(700, 800, by = 10))
stopifnot(isTRUE(all.equal(x2, qlogis(plogis(x2, lower.tail = FALSE, log.p = TRUE), lower.tail = FALSE, log.p = TRUE), tolerance = 64 * .Machine$double.eps)))

. <- 0L
pr <- c(5, 1, 1, 1, 1, 1) / 10
set.seed(1)
N <- rmultinom(3, 4, pr)
expected <- cbind(
    c(1L, ., 1L, 2L, ., .),
    c(1L, 2L, 1L, ., ., .),
    c(2L, ., ., ., ., 2L)
)
stopifnot(identical(expected, N))
names(pr) <- letters[1:6]
N2 <- rmultinom(2, 4, pr)
stopifnot(identical(rownames(N2), letters[1:6]), is.integer(N2))
cat("ok\n")
"#,
        )
        .expect("logistic and rmultinom probe");
    assert_eq!(output, "ok\n");
}

#[test]
fn noncentral_and_discrete_random_wrappers_match_gnu_semantics() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"
stopifnot(
    rchisq(32, df = 0, ncp = 0) == 0,
    dchisq((0:16) / 16, df = 0, ncp = 0) == c(Inf, rep(0, 16))
)

nc <- c(NA, 1)
iN <- is.na(rep_len(nc, 3))
tools::assertWarning(T <- rt(3, 4, ncp = nc))
tools::assertWarning(F <- rf(3, 4, 5, ncp = nc))
tools::assertWarning(B <- rbeta(3, 4, 5, ncp = nc))
stopifnot(identical(iN, is.na(T)), identical(iN, is.na(F)), identical(iN, is.na(B)))

stopifnot(
    is.integer(rbinom(4, 10, 0.5)),
    is.integer(rpois(4, 5)),
    is.integer(rgeom(4, 0.5)),
    is.integer(rhyper(4, 5, 5, 3)),
    is.integer(rnbinom(4, 5, 0.5)),
    is.double(rbinom(4, 1e10, 0.5)),
    identical(suppressWarnings(rbinom(4, NA, 0.5)), rep(NA_integer_, 4)),
    identical(names(formals(stats::rchisq)), c("n", "df", "ncp")),
    identical(names(formals(stats::rbeta)), c("n", "shape1", "shape2", "ncp"))
)
cat("ok\n")
"#,
        )
        .expect("random wrappers probe");
    assert_eq!(output, "ok\n");
}

#[test]
fn birthday_probabilities_and_quantiles_honor_coincidence_count() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
stopifnot(pbirthday(950,coincident=250)==0,pbirthday(950,coincident=200)>0,
          identical(pbirthday(integer()),integer()),identical(qbirthday(numeric()),numeric()),
          pbirthday(5,coincident=6)==0,pbirthday(5,classes=2,coincident=3)==1,
          qbirthday()==23, qbirthday(0,classes=10,coincident=4)==1,
          qbirthday(1,classes=10,coincident=4)==31)
for (k in c(2,3,4,5)) {
    n <- qbirthday(.6, classes=50, coincident=k)
    stopifnot(pbirthday(n,50,k)>=.6,pbirthday(n-1,50,k)<.6)
}
"#,
        )
        .expect("birthday probabilities and quantiles honor coincidence count");
}

#[test]
fn distribution_formals_distinguish_alternatives_from_flags() {
    Session::try_new().expect("initialize session")
        .eval_script(r#"
msg <- function(x) tryCatch(x, error=conditionMessage)
n <- 0L
bump <- function() { n <<- n + 1L; 2 }
stopifnot(
    identical(dnorm(0,,2), dnorm(0,sd=2)),
    identical(pnorm(0,sd=2,1,FALSE,TRUE), pnorm(0,1,2,lower.tail=FALSE,log.p=TRUE)),
    identical(qgamma(.5,2,,.5,TRUE,FALSE), qgamma(.5,shape=2,scale=.5)),
    identical(dnbinom(2,4,,bump(),TRUE), dnbinom(2,mu=2,size=4,log=TRUE)),
    n == 1L,
    identical(msg(dnbinom(1,3,.3,4)), "'prob' and 'mu' both specified"),
    identical(msg(dgamma(bump(),bump(),rate=1,scale=3)), "specify 'rate' or 'scale' but not both"),
    identical(msg(pgamma(1,2,rate=c(1,1),scale=1)), "the condition has length > 1"),
    identical(msg(qpois(lambda=1)), 'argument "p" is missing, with no default'),
    identical(msg(pnorm(1,l=TRUE)), "argument 2 matches multiple formal arguments"),
    identical(msg(dnorm(0,mean=1,mean=2)), 'formal argument "mean" matched by multiple actual arguments'),
    identical(msg(dnorm(0,w=bump())), "unused argument (w = bump())"),
    n == 1L,
    identical(is.nan(pchisq(c(NA_real_,NaN),2,1)), c(FALSE,TRUE))
)
"#)
        .unwrap();
}

#[test]
fn distribution_recycling_preserves_attributes_and_explicit_noncentrality() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
m <- matrix(1:4,2)
v <- c(left=1,right=2)
z <- structure(numeric(), note="empty")
stopifnot(
    identical(dim(dnorm(m)), dim(m)),
    identical(names(dnorm(0, v)), names(v)),
    is.null(names(dnorm(1:2, v))),
    identical(names(pbeta(.5, 2, 3, ncp=v)), names(v)),
    identical(names(qnbinom(.5, 3, mu=v)), names(v)),
    identical(names(dgamma(1, 2, rate=v)), names(v)),
    identical(dpois(z, 1), z),
    identical(dpois(1, z), numeric()),
    identical(pchisq(0, 0, ncp=c(0, 0)), c(1, 1)),
    identical(pchisq(0, 0), 0),
    identical(pbeta(.1, 0, 1), 1),
    is.nan(suppressWarnings(pbeta(.1, 0, 1, ncp=0)))
)
"#,
        )
        .unwrap();
}

#[test]
fn distribution_flags_and_validation_follow_call_evaluation_order() {
    Session::try_new().expect("initialize session")
        .eval_script(r#"
msg <- function(x) tryCatch(x, error=conditionMessage)
stopifnot(
    identical(tryCatch(dnorm(1, log="F"), warning=conditionMessage), "NAs introduced by coercion"),
    identical(tryCatch(dgamma(1,2,rate=1,scale=1), warning=conditionMessage), "specify 'rate' or 'scale' but not both"),
    identical(dnorm(1, log=.5), dnorm(1)),
    identical(dnorm(1, log="0"), dnorm(1)),
    identical(pnorm(1, lower.tail=c(.5,1)), pnorm(1, lower.tail=FALSE)),
    identical(msg(dnorm(factor("x"))), "Non-numeric argument to mathematical function"),
    identical(msg(dbinom(1, "x")), 'argument "prob" is missing, with no default'),
    identical(msg(dnorm(1, "x", stop("sd"))), "sd"),
    identical(msg(dgamma(1, "x", rate="bad")), "non-numeric argument to binary operator"),
    identical(msg(dgamma(1, 2, rate=1i, scale=1)), "specify 'rate' or 'scale' but not both"),
    identical(suppressWarnings(msg(dgamma(1, 2, rate=factor(1:2), scale=1))), "the condition has length > 1")
)
"#)
        .unwrap();
}

#[test]
fn rate_conversion_uses_base_arithmetic_and_global_ops_methods() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
rate <- structure(c(1,2), names=c("x","y"), note="test", class="custom")
stopifnot(identical(names(attributes(dexp(1, rate))), c("note", "class", "names")))
Ops.custom <- function(e1, e2) { gc(); c(k=2, l=1) }
calls <- 0L
getRate <- function() { calls <<- calls + 1L; rate }
expected <- dexp(1, c(k=.5, l=1))
`/` <- function(...) stop("masked operator")
stopifnot(identical(dexp(1, getRate(), log={gc(); FALSE}), expected),
          identical(calls, 1L),
          identical(dgamma(1, 2, rate=rate), dgamma(1, 2, scale=c(k=2, l=1))))
"#,
        )
        .expect("rate conversion and dispatch");
}

#[test]
fn rate_expressions_survive_collection_without_caching_argument_values() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r#"
        invisible(dexp(1, c(x=2)))
        invisible(suppressWarnings(dgamma(1, 2, rate=2, scale=.5)))
    "#,
        )
        .expect("initialize rate expressions");
    let reciprocal = session.heap.packages.rate_reciprocal.expect("reciprocal");
    let check = session
        .heap
        .packages
        .rate_scale_deviation
        .expect("scale check");
    session
        .eval_script(
            r#"
        gc()
        stopifnot(identical(dexp(1, c(y=4, z=5)), c(y=dexp(1, 4), z=dexp(1, 5))),
                  identical(tryCatch(dgamma(1, 2, rate=2, scale=1), error=conditionMessage),
                            "specify 'rate' or 'scale' but not both"))
    "#,
        )
        .expect("fresh arguments after collection");
    assert_eq!(session.heap.packages.rate_reciprocal, Some(reciprocal));
    assert_eq!(session.heap.packages.rate_scale_deviation, Some(check));
    assert!(session.heap.get(reciprocal).is_some());
    assert!(session.heap.get(check).is_some());
}
