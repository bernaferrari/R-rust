#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn solve_drops_null_dimname_components_and_names_vector_answers() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"A <- diag(2)
dimnames(A) <- list(NULL, NULL)
cat('null-inv', is.null(dimnames(solve(A))), '\n')
B <- diag(2)
dimnames(B) <- list(NULL, NULL)
cat('null-rhs', is.null(dimnames(solve(A, B))), '\n')
rownames(B) <- c('br1', 'br2')
cat('rownames-rhs', is.null(dimnames(solve(A, B))), '\n')
Ac <- diag(2)
colnames(Ac) <- c('c1', 'c2')
v <- solve(Ac, c(1, 2))
cat('vec-names', paste(names(v), collapse=','), is.null(dimnames(v)), '\n')
mi <- solve(Ac)
d <- dimnames(mi)
cat('inv', paste(d[[1]], collapse=','), is.null(d[[2]]), '\n')
Bc <- diag(2)
colnames(Bc) <- c('bc1', 'bc2')
d <- dimnames(solve(Ac, Bc))
cat('both-rhs', paste(d[[1]], collapse=','), paste(d[[2]], collapse=','), '\n')
"#,
        )
        .expect("solve dimnames probe");
    assert_eq!(
        output,
        concat!(
            "null-inv TRUE \n",
            "null-rhs TRUE \n",
            "rownames-rhs TRUE \n",
            "vec-names c1,c2 TRUE \n",
            "inv c1,c2 TRUE \n",
            "both-rhs c1,c2 bc1,bc2 \n",
        )
    );
}
