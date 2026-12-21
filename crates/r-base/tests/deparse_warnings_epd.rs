#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn deparse_quote_expressions_pairlists_named_exprs_and_warnings() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"
## withAutoprint returns last evaluated value matching source(expr = ..., echo = TRUE)
CO <- utils::capture.output
c1 <- CO(r1 <- withAutoprint({ formals(withAutoprint); body(withAutoprint) }))
c2 <- CO(r2 <- source(expr = list(quote(formals(withAutoprint)), quote(body(withAutoprint))), echo = TRUE))
stopifnot(identical(c1, c2), identical(r1, r2))

## deparse(..., control = "all") quotes nested symbols/calls, not formulas or pairlists
f <- function(a = 1, mm = c("Abc", "Bde")) { a + 1 }
stopifnot(identical(deparse(list(.chk = body(f)), control = "all"),
                    c("list(.chk = quote({", "    a + 1", "}))")))
stopifnot(identical(eval(parse(text = deparse(list(.chk = body(f)), control = "all"))),
                    list(.chk = body(f))))
stopifnot(identical(deparse(formals(f), control = "all"),
                    'pairlist(a = 1, mm = quote(c("Abc", "Bde")))'))
stopifnot(identical(eval(parse(text = deparse(formals(f), control = "all"))),
                    formals(f)))
stopifnot(identical(deparse(y ~ f(x), control = "all"), "y ~ f(x)"))
stopifnot(identical(deparse(invisible), '.Primitive("invisible")'))

## Named expression vectors round-trip and iterate under for/vapply
nmdExp <- expression(e1 = sin(pi), e2 = cos(-pi))
stopifnot(identical(deparse(nmdExp), "expression(e1 = sin(pi), e2 = cos(-pi))"))
stopifnot(identical(eval(parse(text = deparse(nmdExp, control = "all"))), nmdExp))
stopifnot(identical(vapply(nmdExp, is.call, NA), c(e1 = TRUE, e2 = TRUE)))

## warnings() and summary(warnings()) work even when no warnings are queued
stopifnot(inherits(warnings(), "warnings"))
sw <- summary(warnings())
stopifnot(inherits(sw, "summary.warnings"))
cat("ok\n")
"#,
        )
        .expect("eval-etc deparse/warnings/epd checks");
    assert_eq!(
        output,
        "Warning message:\nIn deparse(y ~ f(x), control = \"all\") : deparse may be incomplete\nok\n"
    );
}

#[test]
fn named_integer_sequences_render_attribute_names_explicitly() {
    Session::try_new().expect("initialize session").eval_script(r#"
seq1 <- structure(2:1,dim=2L,dimnames=list(g=c("x","y")))
named <- structure(1:2,names=c("x","y"),info=list(g="x"))
plain <- structure(1:2,info=list(g="x"))
unnamed <- structure(1:2,dim=2L,dimnames=list(g=NULL))
stopifnot(identical(deparse1(seq1,width.cutoff=500L),
                    'structure(2:1, dim = 2L, dimnames = structure(list(c("x", "y")), names = "g"))'),
          identical(deparse1(named,width.cutoff=500L),
                    'structure(1:2, names = c("x", "y"), info = structure(list("x"), names = "g"))'),
          identical(deparse1(plain), 'structure(1:2, info = list(g = "x"))'),
          identical(deparse1(unnamed), 'structure(1:2, dim = 2L, dimnames = list(g = NULL))'))
"#).unwrap();
}
