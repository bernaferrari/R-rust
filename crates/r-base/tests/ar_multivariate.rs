#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn multivariate_ar_yule_walker_and_predict_match_gnu_regression_lattice() {
    let mut session = Session::try_new().expect("initialize session");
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
    // The two exact GNU transcripts exercise different rounding of the
    // normal inversion polynomial. See scripts/numerical_oracle.R.
    let expected = if r_core::support::extended::USE_EXTENDED {
        concat!(
            "order 2 dimar 2,2,2 series y method Yule-Walker \n",
            "coef 0.854788380640956 0.691908417005473 -0.0837182185163846 \n",
            "preddim 100,2 range -0.507693822682630  0.996869625090948 ok TRUE \n",
        )
    } else {
        concat!(
            "order 2 dimar 2,2,2 series y method Yule-Walker \n",
            "coef 0.854788380640956 0.691908417005471 -0.0837182185163846 \n",
            "preddim 100,2 range -0.507693822682630  0.996869625090949 ok TRUE \n",
        )
    };
    assert_eq!(output, expected);
}

#[test]
fn yule_walker_uses_observed_counts_for_incomplete_time_series() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        x <- ar(presidents, na.action=na.pass)
        stopifnot(x$order==3, x$n.obs==length(presidents)-6L,
                  isTRUE(all.equal(as.numeric(x$ar),c(.6665119,.2800928,-.1716641),tol=1e-6)),
                  isTRUE(all.equal(as.numeric(x$var.pred),96.69082,tol=1e-6)),
                  identical(dim(x$asy.var.coef),c(3L,3L)))
        z <- ar.yw(1:24,aic=FALSE,order.max=4)
        stopifnot(z$order==4,length(z$ar)==4)
    "#,
        )
        .unwrap();
}

#[test]
fn registered_eureka_checks_all_buffers_and_preserves_user_inputs() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        reject <- function(expr) inherits(try(expr,silent=TRUE),"try-error")
        solve.yw <- function(n,r,g,f,v,a) .Fortran(stats:::C_eureka,n,r,g,f,v,a)
        r <- c(1,0.5,0.25)
        g <- c(1,0.5,0.25)
        f <- rep(-1,4)
        v <- a <- double(2)
        stopifnot(reject(solve.yw(0L,r,g,f,v,a)),
                  reject(solve.yw(2L,r[-1],g,f,v,a)),
                  reject(solve.yw(2L,r,g[-1],f,v,a)),
                  reject(solve.yw(2L,r,g,f[-1],v,a)),
                  reject(solve.yw(2L,r,g,f,v[-1],a)),
                  reject(solve.yw(2L,r,g,f,v,a[-1])))
        z <- solve.yw(2L,r,g,f,v,a)
        stopifnot(identical(f,rep(-1,4)), identical(z[[4]],c(.5,.5,-1,0)),
                  identical(z[[5]],c(.75,.75)), identical(z[[6]],c(1,-.5)))
    "#,
        )
        .unwrap();
}

#[test]
fn burg_computes_successive_orders_and_both_prediction_variances() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        x <- c(1,8,4,6,-2,9,3,2,0,3,8,5,9,7,8,0)
        a <- ar.burg(x, aic=FALSE, order.max=4)
        b <- ar(x, method="burg", aic=FALSE, order.max=4, var.method=2)
        stopifnot(a$order==4, b$order==4, identical(a$ar,b$ar),
                  identical(round(a$ar,8),c(-.05460456,.10538297,-.32386107,.14530972)),
                  abs(a$var.pred - 9.656136)<1e-6, abs(b$var.pred-10.3576)<1e-5,
                  all(is.na(a$resid[1:4])), identical(a$resid,b$resid),
                  ar(x,method="burg")$order==12)
        bad <- function(x,p) inherits(try(.Call(stats:::C_Burg,x,p),silent=TRUE),"try-error")
        stopifnot(bad(x,-1L),bad(x,NA_integer_),bad(x,16L),bad(x,2147483647L))
    "#,
        )
        .unwrap();
}

#[test]
fn whittle_selects_the_minimum_aic_and_preserves_copyback_tails() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        x <- c(1,.2,.2,1,.7,.2,.35,.5,.4,.15,.29,.32)
        fit <- function(acf, series, use.aic, buf) {
            .C(stats:::C_multi_yw, acf, 50L, 2L, series, buf, double(12),
               double(12), double(3), 0L, use.aic)
        }
        buf <- c(double(12),99)
        full <- fit(x,2L,0L,buf)
        best <- fit(x,2L,1L,buf)
        stopifnot(full[[9]]==2L, best[[9]]==1L, full[[5]][13]==99,
                  identical(buf,c(double(12),99)),
                  identical(round(full[[5]][9:12],8),c(.22552608,.03774016,.10100640,-.05388838)),
                  identical(round(best[[8]],8),c(-2.04109973,-45.71123003,-40.94423411)),
                  identical(full[6:8], best[6:8]),
                  all(best[[5]][9:12]==0))
        bad <- function(expr) inherits(try(expr,silent=TRUE),"try-error")
        stopifnot(bad(fit(x[-1],2L,0L,buf)),
                  bad(fit(x,2L,0L,double(11))),
                  bad(fit(x,2147483647L,0L,buf)))
    "#,
        )
        .unwrap();
}
