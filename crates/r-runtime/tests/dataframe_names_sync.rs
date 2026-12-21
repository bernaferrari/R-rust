use r_runtime::embed::PureSession;

/// GNU's data-frame name synchronization discipline: dimnames and
/// colnames assignment decompose into row.names + names rather than
/// storing the dimnames attribute, so column extraction through $
/// follows the rename exactly as the oracle arranges.
#[test]
fn dimnames_assignment_synchronizes_names() {
    let mut session = PureSession::try_new().expect("initialize session");
    let script = r#"t <- data.frame(a=1:3, b=4:6)
dimnames(t) <- list(c("x","y","z"), c("A","B"))
cat(paste(t$A,collapse=","), "\n")
cat(paste(names(t),collapse=","), "\n")
cat(paste(colnames(t),collapse=","), "\n")
cat(is.null(attr(t, "dimnames")), "\n")
t2 <- data.frame(a=1:3, b=4:6)
colnames(t2) <- c("A","B")
cat(paste(t2$A,collapse=","), "\n")
a <- anova(lm(sr ~ pop15 + pop75, data=LifeCycleSavings))
cat(paste(round(a$`F value`[1:2],3),collapse=","), "\n")
cat(paste(rownames(a),collapse=","), "\n")
"#;
    let output = session.eval_output(script).unwrap();
    assert_eq!(
        output,
        "1,2,3 \n\
         A,B \n\
         A,B \n\
         TRUE \n\
         1,2,3 \n\
         13.211,3.453 \n\
         pop15,pop75,Residuals \n"
    );
}
