#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn nbinom_mu_kernels_preserve_tail_precision_and_poisson_limits() {
    let mut session = Session::new();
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
    let mut session = Session::new();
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
    let mut session = Session::new();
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
    Session::new()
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
