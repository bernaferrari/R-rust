#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn unname_drops_names_and_dimnames_but_keeps_dim() {
    let mut session = Session::new();
    let output = session
        .eval_script(
            r#"a <- matrix(1:6, 2, dimnames=list(A=NULL, B=NULL))
x <- unname(aperm(a, c('B','A')))
cat(identical(x, matrix(1:6, 3, byrow=TRUE)), paste(dim(x), collapse=','), is.null(attr(x, 'dimnames')), '\n')
d <- data.frame(a=1:2, row.names=c('x','y'))
cat(is.null(names(unname(d))), identical(row.names(unname(d)), row.names(d)), '\n')
"#,
        )
        .expect("unname dimnames probe");
    assert_eq!(output, "TRUE 3,2 TRUE \nTRUE TRUE \n");
}
