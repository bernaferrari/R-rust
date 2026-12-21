#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn matrixops_primitives_dispatch_s3_methods_like_gnu() {
    let mut session = Session::try_new().expect("initialize session");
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
    let mut session = Session::try_new().expect("initialize session");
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

#[test]
fn matrix_extent_and_recycling_diagnostics() {
    Session::try_new().expect("initialize session")
        .eval_script(
            r#"
check <- function(expr) tryCatch({ force(expr); "ok" },warning=conditionMessage,error=conditionMessage)
stopifnot(identical(check(matrix(1:5,5,0)), "non-empty data for zero-extent matrix"),
          identical(check(matrix(1L,0,5)), "ok"),
          identical(check(matrix(1:3,2,2)), "data length [3] is not a sub-multiple or multiple of the number of rows [2]"),
          identical(check(matrix(1:3,1,2)), "data length [3] is not a sub-multiple or multiple of the number of columns [2]"),
          identical(check(matrix(1:4,2,1)), "data length differs from size of matrix: [4 != 2 x 1]"),
          identical(check(matrix(1,NA,1)), "invalid 'nrow' value (too large or NA)"),
          identical(check(matrix(1,2,-1)), "invalid 'ncol' value (< 0)"),
          identical(check(matrix(1,0)), "data is too long"),
          identical(check(matrix(1,2147483647,2147483647)), "too many elements specified"),
          identical(check(matrix(1,'1',1)), "non-numeric matrix extent"),
          identical(dim(matrix(integer(),nrow=0)), c(0L,0L)),
          identical(as.vector(matrix(1:6,2,3,byrow=TRUE)), c(1L,4L,2L,5L,3L,6L)))
"#,
        )
        .expect("matrix extent and recycling diagnostics");
}

#[test]
fn matrix_allocation_obeys_session_memory_limit() {
    let mut session = Session::try_new().expect("initialize session");
    session.heap.limits.memory_cap_bytes = Some(session.heap.payload_bytes() + 120000);
    let error = session.eval_script("matrix(1, 200L, 200L)").unwrap_err();
    assert!(error.to_string().contains("memory limit exceeded"));
    assert!(!session.heap.limits.memory_cap_tripped);
    assert_eq!(session.eval_script("1L").unwrap(), "[1] 1\n");
}

#[test]
fn matrix_operands_survive_gc_in_later_arguments_and_warning_handlers() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
x <- withCallingHandlers(
    matrix(c(10L,20L,30L), nrow={gc(); 2L}, ncol=2L, dimnames=list(c("a","b"),NULL)),
    warning=function(w) {gc();invokeRestart("muffleWarning")})
stopifnot(identical(as.vector(x), c(10L,20L,30L,10L)), identical(rownames(x), c("a","b")))
"#,
        )
        .expect("matrix operands survive gc in later arguments and warning handlers");
}
