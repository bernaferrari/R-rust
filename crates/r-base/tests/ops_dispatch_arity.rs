#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn ops_group_dispatch_precedes_binary_arity_like_gnu() {
    let mut session = Session::try_new().expect("initialize session");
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

#[test]
fn logic_group_dispatch_precedes_binary_arity_like_gnu() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"x <- structure(TRUE, class='testit')
`&.testit` <- function(e1,e2) 'AND'
cat('and',`&`(x),'\n')
`|.testit` <- function(e1,e2) 'OR'
cat('or',`|`(x),'\n')
err <- try(`&`(TRUE), silent=TRUE)
cat('arity', conditionMessage(attr(err,'condition')), '\n', sep='|')
"#,
        )
        .expect("logic dispatch before arity");
    assert_eq!(
        output,
        "and AND \nor OR \narity|1 argument passed to '&' which requires 2|\n"
    );
}
