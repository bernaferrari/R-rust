#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn matrix_distinguishes_conversion_failures_from_nonvectors() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
error <- function(x) tryCatch(matrix(x), error=conditionMessage)
stopifnot(
    identical(error(NULL), "'data' must be of a vector type, was 'NULL'"),
    identical(error(pairlist(1L)), "'data' must be of a vector type, was 'pairlist'"),
    identical(error(quote(a + b)), "'data' must be of a vector type, was 'language'"),
    identical(error(environment()), "cannot coerce type 'environment' to vector of type 'any'"),
    identical(error(function() NULL), "cannot coerce type 'closure' to vector of type 'any'"),
    identical(error(quote(x)), "cannot coerce type 'symbol' to vector of type 'any'"),
    identical(error(.Primitive("+")), "cannot coerce type 'builtin' to vector of type 'any'"),
    identical(error(.Primitive("if")), "cannot coerce type 'special' to vector of type 'any'"),
    identical(matrix(expression(x)), structure(expression(x), dim=c(1L,1L)))
)
"#,
        )
        .unwrap();
}
