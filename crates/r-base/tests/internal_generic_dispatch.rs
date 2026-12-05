#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn internal_generics_dispatch_before_primitive_fallbacks_like_gnu() {
    let mut session = Session::new();
    let output = session
        .eval_script(
            r#"x <- structure(pi, class='testit')
all.testit <- function(..., na.rm=FALSE) 'ALL'
any.testit <- function(..., na.rm=FALSE) 'ANY'
range.testit <- function(..., na.rm=FALSE) 'RANGE'
cat('summary', all(x), any(x), range(x), '\n')
as.call.testit <- function(x) 'ASCALL'
as.complex.testit <- function(x, ...) 'ASCOMPLEX'
as.environment.testit <- function(x) 'ASENV'
as.integer.testit <- function(x, ...) 'ASINTEGER'
as.raw.testit <- function(x) 'ASRAW'
cat('coerce', as.call(x), as.complex(x), as.environment(x), as.integer(x), as.raw(x), '\n')
cumsum.testit <- function(x) 'CUMSUM'
cumprod.testit <- function(x) 'CUMPROD'
cummax.testit <- function(x) 'CUMMAX'
cummin.testit <- function(x) 'CUMMIN'
cat('cum', cumsum(x), cumprod(x), cummax(x), cummin(x), '\n')
dim.testit <- function(x) 'DIM'
dimnames.testit <- function(x) 'DIMNAMES'
is.array.testit <- function(x) 'ISARRAY'
is.matrix.testit <- function(x) 'ISMATRIX'
cat('attrs', dim(x), dimnames(x), is.array(x), is.matrix(x), '\n')
is.finite.testit <- function(x) 'FINITE'
is.infinite.testit <- function(x) 'INFINITE'
is.nan.testit <- function(x) 'NAN'
cat('pred', is.finite(x), is.infinite(x), is.nan(x), '\n')
seq.testit <- function(...) 'SEQINT'
cat('seq', seq.int(x, x), '\n')
"#,
        )
        .expect("internal generic dispatch");
    assert_eq!(
        output,
        "summary ALL ANY RANGE \ncoerce ASCALL ASCOMPLEX ASENV ASINTEGER ASRAW \ncum CUMSUM CUMPROD CUMMAX CUMMIN \nattrs DIM DIMNAMES ISARRAY ISMATRIX \npred FINITE INFINITE NAN \nseq SEQINT \n"
    );
}

#[test]
fn internal_replacement_generics_dispatch_before_attribute_fallbacks_like_gnu() {
    let mut session = Session::new();
    let output = session
        .eval_script(
            r#"x <- structure(pi, class='testit')
`dim<-.testit` <- function(x, value) 'DIMSET'
`dimnames<-.testit` <- function(x, value) 'DIMNAMESSET'
`levels<-.testit` <- function(x, value) 'LEVELSSET'
`names<-.testit` <- function(x, value) 'NAMESSET'
cat('set', `dim<-`(x, 1), `dimnames<-`(x, list('a')), `levels<-`(x, 'a'), `names<-`(x, 'a'), '\n')
"#,
        )
        .expect("internal replacement dispatch");
    assert_eq!(output, "set DIMSET DIMNAMESSET LEVELSSET NAMESSET \n");
}

#[test]
fn internal_generic_fallback_evaluates_first_argument_once() {
    let mut session = Session::new();
    let output = session
        .eval_script(
            r#"n <- 0
side <- function() { n <<- n + 1; 1.2 }
as.integer(side())
cat('evaluations', n, '\n')
"#,
        )
        .expect("single evaluation");
    assert_eq!(output, "[1] 1\nevaluations 1 \n");
}
