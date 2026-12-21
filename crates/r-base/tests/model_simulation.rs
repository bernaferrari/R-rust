#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn simulate_preserves_weighted_fit_labels_and_scopes_explicit_seeds() {
    let mut session = Session::try_new().expect("initialize session");
    session.eval_script(r#"
        set.seed(71)
        m <- lm(mpg ~ hp, data=mtcars, weights=seq_len(nrow(mtcars)))
        before <- .Random.seed
        sim <- simulate(m, 2, seed=7)
        stopifnot(identical(before, .Random.seed),
                  identical(attr(sim,"seed"),structure(7,kind=as.list(RNGkind()))),
                  identical(rownames(sim),rownames(mtcars)),identical(names(sim), c("sim_1","sim_2")),
                  abs(sim[1,1] - 62.717401) < 1e-6)
        a <- simulate(m)
        stopifnot(identical(attr(a,"seed"),before), !identical(before,.Random.seed))
        set.seed(7)
        y <- rnorm(1000, 10, sqrt(10))
        fit <- glm(y ~ 1, family = gaussian(link = "log"))
        simulated <- simulate(fit, 2, seed=1)
        stopifnot(abs(simulated[1,1] - 8.063640) < 1e-6)
    "#).unwrap();
}

#[test]
fn matrix_influence_matches_simplified_univariate_fits() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r#"
        set.seed(7)
        Y <- matrix(rnorm(96), 32, 3)
        X <- matrix(rnorm(160), 32, 5)
        individual <- lapply(1:3, function(j) lm.influence(lm(Y[,j] ~ X)))
        joint <- lm.influence(lm(Y ~ X))
        for (field in c("coefficients", "sigma", "wt.res")) {
            expected <- sapply(individual, `[[`, field, simplify="array", USE.NAMES=FALSE)
            stopifnot(all.equal(unname(joint[[field]]), unname(expected)))
        }
    "#,
        )
        .unwrap();
}
