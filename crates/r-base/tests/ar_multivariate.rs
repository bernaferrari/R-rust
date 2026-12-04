#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn multivariate_ar_yule_walker_and_predict_match_gnu_regression_lattice() {
    let mut session = Session::new();
    let output = session
        .eval_script(
            r#"set.seed(42)
u <- matrix(rnorm(200),100,2)
y <- filter(u, filter=0.8, 'recursive')
est <- ar(y, aic=FALSE, order.max=2)
cat('order',est$order,'dimar',paste(dim(est$ar),collapse=','),'series',est$series,'method',est$method,'\n')
cat('coef',format(est$ar[1,1,1],digits=15),format(est$ar[1,2,2],digits=15),format(est$ar[2,1,1],digits=15),'\n')
xpred <- predict(est,n.ahead=100,se.fit=FALSE)
cat('preddim',paste(dim(xpred),collapse=','),'range',format(range(xpred),digits=15),'ok',all(abs(range(xpred)) < 1),'\n')
"#,
        )
        .expect("multivariate ar probe");
    assert_eq!(
        output,
        concat!(
            "order 2 dimar 2,2,2 series y method Yule-Walker \n",
            "coef 0.854788380640956 0.691908417005472 -0.0837182185163846 \n",
            "preddim 100,2 range -0.507693822682630  0.996869625090948 ok TRUE \n",
        )
    );
}
