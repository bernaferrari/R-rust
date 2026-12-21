#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn fisher_exact_rxc_and_simulated_tables_follow_gnu() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"show <- function(label, value) cat(label, sprintf('%.17g', value), '\n', sep=' ')
show('2x2', fisher.test(matrix(c(3,1,1,3),2,byrow=TRUE), pval.only=TRUE)$p.value)
show('diag-exact', fisher.test(diag(1:3))$p.value)
set.seed(1)
show('diag-sim', fisher.test(diag(1:3), simulate.p.value=TRUE)$p.value)
score <- c(rep(0,14),rep(1,29),rep(2,16))
dd <- data.frame(group=1, score=score)[rep(1:59,2),]
dd[,'group'] <- c(rep('DOG',59), rep('kitty',59))
pv <- with(dd, fisher.test(score, group)$p.value)
cat('factor-range', pv >= 0 && pv <= 1, '\n')
"#,
        )
        .expect("fisher exact/simulated probe");
    assert_eq!(
        output,
        concat!(
            "2x2 0.4857142857142856 \n",
            "diag-exact 0.016666666666666656 \n",
            "diag-sim 0.02048975512243878 \n",
            "factor-range TRUE \n",
        )
    );
}
