use r_runtime::embed::PureSession;

// Pinned GNU R devices have different fonts. Exercise the common layout
// invariants here and the same-font numeric oracle in r-graphics.
#[test]
fn expression_extents_share_the_portable_plotmath_layout() {
    let code = r#"
pdf(NULL, width=8, height=6)
labels <- expression(symbol("abc"),symbol("\245"),infinity,math(x),italic(x),scriptstyle(x~~y),scriptstyle(x*y),NA,TRUE,NA_integer_,sqrt(x,3),sqrt(x),x[1]^2,phantom(x),x,x+y,NA_real_,NA_character_)
w <- strwidth(labels,"inches")
h <- strheight(labels,"inches")
cat(length(w),length(h),length(strwidth(expression(),"inches")),"\n")
cat(w[1]>0,w[2]==w[3],w[4]==w[5],w[6]>w[7],w[8]==0,w[9]==0,w[10]>0,w[11]>w[12],h[13]>h[12],"\n")
cat(w[14]==w[15],h[14]==h[15], w[10]==w[17],w[10]==w[18],w[16]==strwidth(quote(x+y),"inches"),"\n")
cat(strwidth(quote(x),"inches",cex=2)==2*w[15],strwidth(quote(x),"inches",font=2)==w[15],"\n")
plot.new()
cat(abs(strwidth(quote(x),"figure")*8-w[15]) < 1e-8, strheight(quote(x)) > 0,"\n")
cat(tryCatch(strwidth(expression(group(x))),error=conditionMessage),"\n")
invisible(dev.off())
"#;
    assert_eq!(
        PureSession::try_new()
            .expect("initialize session")
            .eval_output(code)
            .unwrap(),
        concat!(
            "18 18 0 \n",
            "TRUE TRUE TRUE TRUE TRUE TRUE TRUE TRUE TRUE \n",
            "TRUE TRUE TRUE TRUE TRUE \n",
            "TRUE TRUE \n",
            "TRUE TRUE \n",
            "invalid group specification \n",
        )
    );
}
