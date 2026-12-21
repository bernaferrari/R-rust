#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn smooth_spline_tiny_range_round_infinite_digits_and_character_stack_match_gnu() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"dt <- seq(as.POSIXct('2011-01-01'), as.POSIXct('2011-01-01 10:00:00'), by='min')
x <- as.double(dt)
y <- sin(seq_along(x) * 3 * pi/180)
s <- smooth.spline(x, y)
cat('lens',length(s$x),length(x),'nknots',length(s$fit$knot),'lambda',format(s$lambda,digits=8),'crit',format(s$cv.crit,digits=8),'\n')
xx <- pi^(-6:6)
cat('signif neginf same1', identical(signif(xx,-Inf), signif(xx,1L)), '\n')
r <- round(xx,-Inf)
cat('round neginf zero', identical(r, rep(0,length(xx))), 'signbits', paste(1/r,collapse=','), '\n')
cat('round posinf', paste(format(round(c(pi,-pi,0,-0,Inf,-Inf,NA), Inf),digits=8),collapse='|'), '\n')
DF <- data.frame(a = letters[1:3], b = letters[4:6], stringsAsFactors = FALSE)
DF2 <- stack(DF)
cat('df2 classes',paste(sapply(DF2,class),collapse=','),'values',paste(DF2$values,collapse=','),'ind',paste(DF2$ind,collapse=','),'names',paste(names(DF2),collapse=','),'\n')
DF3 <- unstack(DF2)
cat('df3 classes',paste(sapply(DF3,class),collapse=','),'names',paste(names(DF3),collapse=','),'a',paste(DF3$a,collapse=','),'b',paste(DF3$b,collapse=','),'df',is.data.frame(DF3),'\n')
DF4 <- stack(DF[1])
u4 <- unstack(DF4)
cat('df4 identical',identical(u4,DF[1]),'u4class',paste(class(u4),collapse=','),'names',paste(names(u4),collapse=','),'colclass',class(u4[[1]]),'\n')
"#,
        )
        .expect("round smooth stack probe");
    // The pinned GNU builds differ in both sin() and FP contraction.
    // Keep an exact eight-digit comparison on each reference platform.
    let lambda = if cfg!(all(
        target_os = "linux",
        target_arch = "x86_64",
        target_env = "gnu"
    )) {
        "4.2345355e-12"
    } else {
        "4.234666e-12"
    };
    assert_eq!(
        output,
        format!(
            concat!(
                "lens 601 601 nknots 131 lambda {} crit 2.1094679e-11 \n",
                "signif neginf same1 TRUE \n",
                "round neginf zero TRUE signbits Inf,Inf,Inf,Inf,Inf,Inf,Inf,Inf,Inf,Inf,Inf,Inf,Inf \n",
                "round posinf  3.1415927|-3.1415927| 0.0000000| 0.0000000|       Inf|      -Inf|        NA \n",
                "df2 classes character,factor values a,b,c,d,e,f ind a,a,a,b,b,b names values,ind \n",
                "df3 classes character,character names a,b a a,b,c b d,e,f df TRUE \n",
                "df4 identical TRUE u4class data.frame names a colclass character \n",
            ),
            lambda
        )
    );
}
