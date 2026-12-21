#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn autoload_env_setnames_kmeans_cor_body_formals_and_array_match_gnu() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"
stopifnot(identical(as.environment("Autoloads"), .AutoloadEnv))
stopifnot(ls("Autoloads") == ls(envir = .AutoloadEnv), allow.logical0 = TRUE)

stopifnot(is.na(var(1)), !is.nan(var(1)))
X <- cbind(c(1, 2, NA, 4, 5), c(2, 3, 4, 5, 6))
stopifnot(all.equal(
    cov(X, X, method = "spearman", use = "complete"),
    cov(na.omit(X), na.omit(X), method = "spearman")
))
tools::assertError(cov(1:6, f <- gl(2, 3)))
tools::assertError(var(f))
tools::assertError(sd(f))
tools::assertError(is.nan(list(1, NaN, NA)))

rr <- c(rep(-0.4, 5), rep(-0.4 - 1.11e-16, 14), -.5)
r. <- signif(rr, 12)
k3 <- kmeans(rr, 3, trace = 2)
stopifnot(inherits(k3, "kmeans"))
stopifnot(inherits(try(kmeans(r., 3), silent = TRUE), "try-error"))
set.seed(23)
x <- rbind(
    matrix(rnorm(100, sd = 0.3), ncol = 2),
    matrix(rnorm(100, mean = 1, sd = 0.3), ncol = 2)
)
k1 <- kmeans(x, 1)
k2 <- kmeans(x, centers = k1$centers)
stopifnot(all.equal(k1, k2), k1$cluster == 1)

tools::assertError(array(1, 2:3, dimnames = "foo"))
d <- c(A = 2L, B = 3L)
stopifnot(identical(dim(array(1:6, d)), d))

opts <- setNames(, c("bzip2", "xz", "gzip"))
stopifnot(identical(opts, c(bzip2 = "bzip2", xz = "xz", gzip = "gzip")))

x <- NULL
tools::assertWarning(body(x) <- body(mean))
x <- NULL
tools::assertWarning(formals(x) <- formals(mean))
x <- NULL
tools::assertWarning(f <- body(x))
stopifnot(is.null(f))
x <- NULL
tools::assertWarning(f <- formals(x))
stopifnot(is.null(f))

by <- function(a, b, c) "Bye!"
stopifnot(identical(names(formals("by")), letters[1:3]))
cat("OK\n")
"#,
        )
        .expect("regtests unblock probe");
    assert!(output.ends_with("OK\n"), "unexpected output: {output:?}");
}
