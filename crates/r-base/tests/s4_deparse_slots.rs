#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn nested_s4_deparse_uses_declared_slots_and_leaves_other_attributes_intact() {
    Session::new().eval_script(r##"
mixW <- setClass("mixW", contains = "numeric")
Summ <- setClass("Summ", representation(call = "language", wts = "mixW"))
S <- Summ(call = quote(foo(x)), wts = structure(mixW(pi), CA="sunny"))
stopifnot(identical(deparse(S), 'new("Summ", call = foo(x), wts = new("mixW", .Data = 3.14159265358979))'),
          identical(attr(S@wts,"CA"), "sunny"),
          grepl(r"(\$ CA: chr "sunny")", capture.output(str(S))[5]))
A <- setClass("A",slots=c(z="character",a="numeric"))
B <- setClass("B",contains="A",slots=c(w="logical"))
b <- B(z="z",a=3,w=TRUE)
attr(b, "auxiliary") <- new.env()
options(warn=2)
stopifnot(identical(deparse(b,control="all"), 'new("B", w = TRUE, z = "z", a = 3)'))
a <- mixW(1:3)
names(a) <- letters[1:3]
attr(a, "extra") <- new.env()
stopifnot(identical(deparse(a, control="all"), 'new("mixW", .Data = 1:3)'))
"##).unwrap();
}
