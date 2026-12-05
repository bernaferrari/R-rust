#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn matrixops_primitives_dispatch_s3_methods_like_gnu() {
    let mut session = Session::new();
    let output = session
        .eval_script(
            r#"x <- structure(pi, class='testit')
xx <- structure('OK', class='testOK')
for (f in c('%*%','crossprod','tcrossprod')) {
  ff <- get(f, .GenericArgsEnv)
  body(ff) <- xx
  assign(paste(f,'testit',sep='.'), ff, .GlobalEnv)
  res <- if(f == '%*%') eval(substitute(ff(x,x), list(ff=as.name(f)))) else eval(substitute(ff(x), list(ff=as.name(f))))
  cat(f, isTRUE(res == xx), typeof(res), paste(class(res), collapse=','), '\n', sep='|')
}
"#,
        )
        .expect("matrixOps S3 dispatch");
    assert_eq!(
        output,
        "%*%|TRUE|character|testOK|\ncrossprod|TRUE|character|testOK|\ntcrossprod|TRUE|character|testOK|\n"
    );
}

#[test]
fn matrixops_group_methods_and_operand_promises_follow_gnu() {
    let mut session = Session::new();
    let output = session
        .eval_script(
            r#"x <- structure(pi, class='testit')
`matrixOps.testit` <- function(x, y = NULL, ...) 'GROUP'
cat('mat', x %*% x, 'cp', crossprod(x), 'tcp', tcrossprod(x), '\n')
n <- 0
make <- function() { n <<- n + 1; structure(pi, class='testit') }
`%*%.testit` <- function(x, y) 'SPECIFIC'
cat('specific', make() %*% make(), 'evaluations', n, '\n')
"#,
        )
        .expect("matrixOps group dispatch");
    assert_eq!(
        output,
        "mat GROUP cp GROUP tcp GROUP \nspecific SPECIFIC evaluations 2 \n"
    );
}
