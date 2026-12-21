#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn shapiro_wilk_matches_gnu_small_and_large_samples() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
sizes <- c(4L,5L,6L,10L,11L,12L,30L)
expected <- c(0.9718770576209,0.967173935968,0.9605549608007,0.8923673075239,
              0.8698423287838,0.8757314433659,0.2662326791297)
for (i in seq_along(sizes)) {
    x <- seq_len(sizes[i])
    h <- shapiro.test(x)
    stopifnot(inherits(h,"htest"), identical(names(h$statistic),"W"),
              identical(h$data.name,"x"), abs(h$p.value - expected[i]) < 1e-11)
}
stopifnot(identical(shapiro.test(c(0,0,1))$p.value,0),
          abs(shapiro.test(c(NA,0,1,2,3)*1e-20)$p.value-expected[1L]) < 1e-11,
          identical(tryCatch(shapiro.test(1:2),error=conditionMessage),
                    "sample size must be between 3 and 5000"),
          identical(tryCatch(shapiro.test(rep(2,4)),error=conditionMessage),
                    "all 'x' values are identical"),
          identical(tryCatch(.Call(stats:::C_SWilk, 1:5001),error=conditionMessage),
                    "ifault=2. This should not happen"))
"#,
        )
        .unwrap();
}

#[test]
fn conditional_poisson_matches_gnu_alternatives() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
x <- c(3,7)
time <- c(1,3)
p <- poisson.test(x, time, r=2)
stopifnot(identical(p$method,"Comparison of Poisson rates"),
          identical(p$data.name,"x time base: time"),
          identical(names(p$estimate),"rate ratio"),
          abs(p$p.value-0.749177344)<1e-14,
          abs(p$estimate-9/7)<1e-14,
          all(abs(p$conf.int-c(0.2145366014433,5.631922317642))<1e-11),
          abs(poisson.test(x,time,r=2,alternative="less")$p.value-0.3822806016)<1e-14,
          abs(poisson.test(x,time,r=2,alternative="greater")$p.value-0.8327102464)<1e-14,
          abs(poisson.test(x,time,r=2,two.sided.method="central")$p.value-0.7645612032)<1e-14,
          identical(poisson.test(c(0,0))$p.value, 1),
          identical(tryCatch(poisson.test(-1),error=conditionMessage),
                    "'x' must be finite, nonnegative, and integer"))
"#,
        )
        .unwrap();
}
