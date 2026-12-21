#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn newdata_recomputes_both_formula_and_call_offsets() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        DF <- data.frame(counts = c(18, 17, 15, 20, 10, 20, 25, 13, 12),
                         outcome = gl(3, 1, 9), treatment = gl(3, 3),
                         exposure = c(1.17, 1.78, 1, 2.36, 2.58, 0.8, 2.51, 1.16, 1.77))
        a <- glm(counts ~ outcome + treatment + offset(log(exposure)), family=poisson, data=DF)
        b <- glm(counts ~ outcome + treatment, offset=log(exposure), family=poisson, data=DF)
        for (fit in list(a,b)) {
            stopifnot(all.equal(model.offset(model.frame(fit)),log(DF$exposure)),
                      all.equal(predict(fit),predict(fit,newdata=DF)),
                      all.equal(predict(fit,se.fit=TRUE),predict(fit,newdata=DF,se.fit=TRUE)))
            expanded <- DF
            expanded$exposure <- 2 * DF$exposure
            stopifnot(all.equal(predict(fit,newdata=expanded),predict(fit)+log(2)))
        }
        x <- list(a=1:3,b=2:4,c=3:5,"(offset)"=rep(0.5,3))
        attr(x,"terms") <- structure(list(),offset=c(2L,3L))
        stopifnot(identical(model.offset(x),c(5.5,7.5,9.5)),is.null(model.offset(list())))
    "#,
        )
        .unwrap();
}
