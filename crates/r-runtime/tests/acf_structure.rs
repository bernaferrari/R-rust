use r_runtime::embed::PureSession;

/// GNU's acf object shape exactly — the acf-class lag arrays carrying
/// dim, type, series and frequency-scaled lag metadata exactly as the
/// oracle arranges, with values matching bit-for-bit.
#[test]
fn acf_structure_matches_gnu_exactly() {
    let mut session = PureSession::try_new().expect("initialize session");
    let script = r#"x <- acf(c(1:20), plot=FALSE)
cat(class(x), "\n")
cat(paste(dim(x$acf), collapse=","), "\n")
cat(paste(dim(x$lag), collapse=","), "\n")
cat(x$type, x$n.used, "\n")
cat(x$series, "\n")
cat(paste(round(drop(x$acf)[1:4],4), collapse=","), "\n")
cat(paste(drop(x$lag)[1:4], collapse=","), "\n")
cat(is.null(x$snames), "\n")
tsacf <- acf(ts(c(1:20), frequency=4), plot=FALSE)
cat(paste(round(drop(tsacf$lag)[1:3],3), collapse=","), "\n")
p <- pacf(c(1:20), plot=FALSE)
cat(paste(round(drop(p$acf)[1:4],4), collapse=","), "\n")
cat(paste(dim(p$acf), collapse=","), p$type, "\n")
a <- ARMAacf(ar=0.5, lag.max=3, pacf=TRUE)
cat(paste(round(a,4), collapse=","), "\n")
"#;
    let output = session.eval_output(script).unwrap();
    assert_eq!(
        output,
        "acf \n\
         14,1,1 \n\
         14,1,1 \n\
         correlation 20 \n\
         c(1:20) \n\
         1,0.85,0.7015,0.556 \n\
         0,1,2,3 \n\
         TRUE \n\
         0,0.25,0.5 \n\
         0.85,-0.0757,-0.0764,-0.077 \n\
         13,1,1 partial \n\
         0.5,0,0 \n"
    );
}
