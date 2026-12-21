use r_runtime::embed::PureSession;

#[test]
fn each_group_calls_its_primitive_default_with_the_original_operands() {
    let mut session = PureSession::try_new().expect("initialize session");
    let result = session
        .eval_output(
            r#"
        Math.foo <- function(x, ...) structure(NextMethod(), class = class(x))
        Ops.foo <- function(e1, e2) structure(NextMethod(), class = "foo")
        Summary.foo <- function(..., na.rm = FALSE) NextMethod()
        Complex.foo <- function(z) structure(NextMethod(), class = class(z))
        x <- structure(c(-1, 2), class = "foo")
        z <- structure(1 + 2i, class = "foo")
        expr <- quote(f(1L, b = 2L))
        stopifnot(identical(class(abs(x)), "foo"), identical(class(x + 1), "foo"),
                  sum(x) == 1, identical(class(Re(z)), "foo"),
                  identical(expr, unserialize(serialize(expr, NULL))))
        Ops.expr <- function(e1,e2) deparse(substitute(e1))
        w <- structure(1,class="expr")
        stopifnot(identical(w + 1,"w"))
        Ops.first <- function(e1,e2) paste0("first ",NextMethod())
        Ops.second <- function(e1,e2) paste0("second ",unclass(NextMethod()))
        stopifnot(identical(structure(2,class=c("first","second"))+1,"first second 3"))
        inherited <- structure(c(1, 2), class="unhandled") + 1
        stopifnot(identical(class(inherited), "unhandled"))
        f <- function() { on.exit(gc()); return(c(4L, 5L)) }
        stopifnot(identical(f(), c(4L, 5L)))
        cat("group and serialization contracts passed")
      "#,
        )
        .unwrap();
    assert_eq!(result.trim(), "group and serialization contracts passed");
}

#[test]
fn time_series_arithmetic_uses_the_registered_stats_methods() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.enable_browser_files();
    let output = session
        .eval_output(include_str!("fixtures/stats-namespace-public-contract.R"))
        .unwrap();
    assert_eq!(
        output,
        include_str!("fixtures/stats-namespace-public-contract.out")
    );
}
