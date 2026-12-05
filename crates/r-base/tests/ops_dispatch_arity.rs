#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn ops_group_dispatch_precedes_binary_arity_like_gnu() {
    let mut session = Session::new();
    let output = session
        .eval_script(
            r#"x <- structure(pi, class='testit')
`!=.testit` <- function(e1,e2) 'OK'
cat('one',`!=`(x),'\n')
`==.testit` <- function(e1,e2) 'EQ'
cat('eq',`==`(x),'\n')
`+.testit` <- function(e1,e2) 'PLUS'
cat('plus',`+`(x),'\n')
"#,
        )
        .expect("Ops dispatch before arity");
    assert_eq!(output, "one OK \neq EQ \nplus PLUS \n");
}
