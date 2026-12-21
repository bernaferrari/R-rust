#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn complex_group_primitives_match_the_z_formal_like_gnu() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script("try(Arg(zZ=NULL),silent=TRUE); cat(geterrmessage())\n")
        .expect("Arg matching probe");
    assert_eq!(
        output,
        "Error in Arg(zZ = NULL) : unused argument (zZ = NULL)\n"
    );
}

#[test]
fn match_call_ignores_diagnostic_frames_when_selecting_its_default_definition() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"f <- function(x, payload) UseMethod("f")
f.default <- function(x, payload) {
    call <- match.call()
    stopifnot(identical(call, match.call()))
    eval(quote(match.call()))
}
g <- function(x) stopifnot(identical(match.call(), quote(g(x=1))))
g(1)
stopifnot(identical(f(1, stop("must stay lazy")),
                    quote(f.default(x=1, payload=stop("must stay lazy")))))
stopifnot(identical(f(2), quote(f.default(x=2))))
"#,
        )
        .unwrap();
}

#[test]
fn top_level_match_call_retains_its_head_and_matches_its_own_formals() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"m <- match.call
stopifnot(identical(m(), quote(m())))
stopifnot(identical(m(NULL), quote(m(definition=NULL))))
stopifnot(identical(m(expand.dots=FALSE), quote(m(expand.dots=FALSE))))
stopifnot(identical(m(call=quote(test(1, 2))), quote(test(definition=1, call=2))))
stopifnot(identical(m(match.call, quote(test(1, 2))), quote(test(definition=1, call=2))))
stopifnot(identical(tryCatch(m(1),error=conditionMessage),"invalid 'definition' argument"))
"#,
        )
        .unwrap();
}

#[test]
fn complex_concatenation_and_cumulative_missing_components() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
cx <- function(r,i) complex(real=r, imaginary=i)
NA.1 <- cx(NA, 1)
NA.2 <- cx(NA, 2)
NA_C <- NA_complex_ # = complex(r=NA, i=NA)
y <- x <- c(1+1i, NA, 3)
stopifnot(identical(x[2], cx(NA,0))) # newly true
y[2] <- NA.1
stopifnot(exprs = {
    identical(Im(cumsum(x)), cumsum(Im(x)))
    identical(Re(cumsum(x)), cumsum(Re(x)))
    identical(Im(cumsum(y)), cumsum(Im(y)))
    identical(Re(cumsum(y)), cumsum(Re(y)))
    identical( sum(x), tail( cumsum(x), 1L))
    identical(prod(x), tail(cumprod(x), 1L))
    identical(cumsum (x), c(1+1i, NA.1, NA.1)) # new
    identical(cumsum (y), c(1+1i, NA.2, NA.2)) #  "
    identical(cumprod(x), c(1+1i, NA_C, NA_C))
})
stopifnot(identical(Im(c(NA_integer_, NA_real_, NaN, 1i, NA_complex_)), c(0,0,0,1,NA)))
z <- cx(c(1, NaN, 3, 4), c(1, 2, 3, NA))
for (v in list(cumsum(z), cumprod(z))) {
    stopifnot(identical(Re(v), c(1, NaN, NaN, NA)),
              identical(Im(v), c(1, NaN, NaN, NA)))
}
z <- cx(c(1,2,3), c(NA,1,3))
stopifnot(identical(Re(cumsum(z)), c(1,3,6)), all(is.na(Im(cumsum(z)))))
"#,
        )
        .expect("complex concatenation and cumulative missing components");
}
