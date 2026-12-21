use r_runtime::embed::PureSession;

/// GNU's anyNA behavior exactly — non-recursive scans counting only
/// scalar-missing elements, recursion descending through nested lists
/// and pairlists, classed elements dispatching their anyNA method at
/// every depth with TRUE affirming and NA itself reading as missing
/// evidence, and anyNA.data.frame scanning columns exactly as the
/// oracle arranges.
#[test]
fn anyna_recursive_lattice_matches_gnu() {
    let mut session = PureSession::try_new().expect("initialize session");
    let script = r#"cat(anyNA(list(1, NA)), "\n")
cat(anyNA(list(1, c(NA, 2))), "\n")
cat(anyNA(list(list(NA))), "\n")
cat(anyNA(list(list(NA)), recursive=TRUE), "\n")
cat(anyNA(list(1, c(NA, 2)), recursive=TRUE), "\n")
cat(anyNA(data.frame(a=c(1,NA))), "\n")
cat(anyNA(list(a="x", b=NULL)), "\n")
cat(anyNA(pairlist(1, NA)), "\n")
anyNA.foo <- function(x, ...) TRUE
x <- structure(1, class="foo")
cat(anyNA(x), "\n")
cat(anyNA(list(a=x)), "\n")
cat(anyNA(list(a=x), recursive=TRUE), "\n")
cat(anyNA(list(list(x)), recursive=TRUE), "\n")
anyNA.nan <- function(x, ...) NA
n1 <- structure(1, class="nan")
cat(paste(anyNA(n1),collapse=","), "\n")
cat(anyNA(list(a=n1), recursive=TRUE), "\n")
cat(anyNA(list(a=list(b=n1)), recursive=TRUE), "\n")
anyNA.baz <- function(x, ...) stop("method-error")
z <- structure(1, class="baz")
cat(tryCatch(anyNA(z), error=function(x) paste("ERR",conditionMessage(x))), "\n")
"#;
    let output = session.eval_output(script).unwrap();
    assert_eq!(
        output,
        "TRUE \n\
         FALSE \n\
         FALSE \n\
         TRUE \n\
         TRUE \n\
         TRUE \n\
         FALSE \n\
         TRUE \n\
         TRUE \n\
         FALSE \n\
         TRUE \n\
         TRUE \n\
         NA \n\
         TRUE \n\
         TRUE \n\
         ERR method-error \n"
    );
}

#[test]
fn original_recursive_dispatch_fixture_matches_pinned_gnu() {
    let mut session = PureSession::try_new().expect("initialize session");
    let script = include_str!("fixtures/anyna-dispatch/contract.R");
    let expected = include_str!("fixtures/anyna-dispatch/contract.out");
    assert_eq!(session.eval_output(script).unwrap(), expected);
}
