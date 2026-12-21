use r_runtime::embed::PureSession;

/// GNU's chol arrangement exactly — the non-pivot path erroring at the
/// exact failing minor, the pivoted dpstrf path answering pivot and
/// rank attributes, the rank-deficiency warning, and complete-pivoting
/// reordering all byte-identical to the oracle.
#[test]
fn chol_factorization_matches_gnu() {
    let mut session = PureSession::try_new().expect("initialize session");
    let script = r#"cat(tryCatch(chol(matrix(c(1,2,2,4),2)), error=function(x) paste0("[", conditionMessage(x), "]")), "\n")
cat(paste(round(chol(matrix(c(4,2,2,3),2)),6),collapse=","), "\n")
c2 <- chol(matrix(c(4,2,2,3),2), pivot=TRUE)
cat(paste(round(c2,6),collapse=","), "\n")
cat(paste(attr(c2,"pivot"),collapse=","), attr(c2,"rank"), "\n")
cat(tryCatch(chol(matrix(c(0,0,0,1),2)), error=function(x) paste0("[", conditionMessage(x), "]")), "\n")
cat(tryCatch(chol(matrix(c(1,2,2,4),2), pivot=TRUE), warning=function(x) paste("WARN", conditionMessage(x))), "\n")
c1 <- chol(matrix(c(1,0,0,9),2), pivot=TRUE)
cat(paste(round(c1,5),collapse=","), "\n")
cat(paste(attr(c1,"pivot"),collapse=","), "\n")
cat(paste(round(chol2inv(chol(matrix(c(4,2,2,4),2))),5),collapse=","), "\n")
"#;
    let output = session.eval_output(script).unwrap();
    assert_eq!(
        output,
        "[the leading minor of order 2 is not positive] \n\
         2,0,1,1.414214 \n\
         2,0,1,1.414214 \n\
         1,2 2 \n\
         [the leading minor of order 1 is not positive] \n\
         WARN the matrix is either rank-deficient or not positive definite \n\
         3,0,0,1 \n\
         2,1 \n\
         0.33333,-0.16667,-0.16667,0.33333 \n"
    );
}
