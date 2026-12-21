#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn list_expression_and_frame_modes_preserve_gnu_attributes() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
## checking is.vector(as.vector(.)) for lists and expressions
L0 <- list(a = quote(a+b), b = quote(B^2))
L <- structure(L0, foo = "bar")
E <- as.expression(L)
(do.isas.vector.experi <- as.logical(
     Sys.getenv("_R_IS_AS_VECTOR_EXPERIMENTS_", FALSE)))
stopifnot(exprs = {
    identical(E, as.expression(L))
    identical(L, as.list(E))
}); if(do.isas.vector.experi) stopifnot(exprs = {
    identical(vL <- as.vector(L), L0)
    is.vector(vL)
    identical(vE <- as.vector(E), as.expression(L0))
    is.vector(vE)
})
## is.vector(.) gave FALSE, as "foo" attribute was kept
d.f <- USArrests
## as.vector.data.frame() --> is.vector(as.vector(d.f))
stopifnot(exprs = {
    ! is.vector(data.frame(a=1))
    is.vector(as.vector(d.f) -> l.df)
    identical(as.vector(d.f, mode="list"), l.df)
    identical(as.list(d.f),                l.df)
})
x <- structure(list(a=1,b=2), class="box", note="kept")
y <- as.expression(x)
stopifnot(identical(attributes(x), attributes(y)),
          identical(as.list(y), x), identical(as.vector(x), x))
attr(y, "note") <- NULL
stopifnot(identical(attr(x, "note"), "kept"))
"##,
        )
        .unwrap();
}
