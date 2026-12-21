#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn derivative_table_matches_the_gnu_oracle_byte_exactly() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(include_str!(
            "../../r-runtime/tests/fixtures/deriv-table-audit.R"
        ))
        .expect("derivative table audit");
    assert_eq!(
        output,
        include_str!("../../r-runtime/tests/fixtures/deriv-table-audit.out")
    );
}

#[test]
fn derivative_symbols_preserve_missing_labels_and_atom_parentheses() {
    Session::try_new().expect("initialize session").eval_script(r#"
stopifnot(identical(names(formals(deriv(quote(x),NA_character_,TRUE))), "NA"),
          identical(names(formals(deriv(quote(x),"x",NA_character_))), "NA"),
          identical(deriv(quote(sin(x)*sin(x)), "x",tag=NA_character_),
                    deriv(quote(sin(x)*sin(x)), "x",tag="NA")))
err <- function(x) tryCatch(x, error=conditionMessage)
long <- strrep("x",10001L)
stopifnot(identical(err(deriv(quote(x),long)), "variable names are limited to 10000 bytes"),
          identical(err(deriv(quote(x),"x",long)), "variable names are limited to 10000 bytes"),
          identical(err(deriv(expression(),NULL,tag="")), "attempt access index 0/0 in VECTOR_ELT"),
          identical(err(deriv(quote(bad(x)),c("x",""))), "Function 'bad' is not in the derivatives table"))
f <- deriv3(quote((x)*x), "x", "x")
stopifnot(identical(body(f)[[2L]],quote(.value <- (x)*x)),
          identical(as.numeric(attr(f(2), "gradient")),4))
z <- deriv(quote((x+NA_real_)*(x+NA_real_)), "x")
stopifnot(identical(z[[1L]][[2L]],quote(.value <- (x+NA_real_)*(x+NA_real_))))
"#).unwrap();
}

#[test]
fn derivative_late_argument_can_detach_source_collect_reenter_and_fail() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
local({
    captured <- 2
    payload <- list(expression((x+y)*(x+y)), c("x","y"), function(x=captured,y=3) NULL)
    proto <- payload[[3L]]
    f <- stats::deriv3(payload[[1L]], payload[[2L]], payload[[3L]], tag={
        payload <- NULL
        gc()
        stopifnot(identical(D(quote(x*x), "x"), quote(x+x)))
        ".tmp"
    }, hessian={gc();TRUE})
    gc()
    stopifnot(identical(environment(f), environment(proto)),
              identical(formals(f), formals(proto)))
    ans <- f()
    stopifnot(identical(as.numeric(ans),25),
              identical(dimnames(attr(ans,"gradient")), list(NULL,c("x","y"))),
              identical(as.numeric(attr(ans,"gradient")), c(10,10)),
              identical(dim(attr(ans,"hessian")), c(1L,2L,2L)),
              identical(as.numeric(attr(ans,"hessian")), rep(2,4)))
    failure <- tryCatch(deriv3(quote(x*x), "x",
                                hessian={gc(); stop("interrupted provider")}),
                        error=conditionMessage)
    stopifnot(identical(failure,"interrupted provider"))
    gc()
    stopifnot(identical(ans, f()))
})
"#,
        )
        .unwrap();
}
