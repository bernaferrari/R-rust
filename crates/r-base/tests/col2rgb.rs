#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn gnu_color_names_channels_and_diagnostics() {
    Session::try_new().expect("initialize session").eval_script(r##"
pp <- palette(); names(pp) <- pp
stopifnot(identical(colnames(col2rgb(pp)), unname(pp)),
          all(col2rgb(pp) == col2rgb(1:8)))
m <- col2rgb(c(a="#abc",b="#abcd",c="light BL ue",d=NA_character_), {gc(); 1L})
stopifnot(identical(dimnames(m),list(c("red","green","blue","alpha"),letters[1:4])),
          identical(as.vector(m),as.integer(c(170,187,204,255,170,187,204,221,173,216,230,255,255,255,255,0))),
          identical(col2rgb(c(a=NA),TRUE), col2rgb(c(a="transparent"),"True")),
          identical(col2rgb(c(NA_integer_,NA_integer_)),col2rgb(c("NA","transparent"))),
          identical(col2rgb(array("red",dim=1,dimnames=list("a"))),col2rgb(c(a="red"))),
          identical(col2rgb(factor(c(a="red",b="blue"))),col2rgb(c("red","blue"))),
          identical(col2rgb(c(a=0.8,b=2.7,c=NaN),1),col2rgb(c(a="transparent",b="2",c="NA"),TRUE)),
          identical(col2rgb(NULL),col2rgb(setNames(character(),character()))),
          identical(dim(col2rgb(NULL)),c(3L,0L)))
palette(c("#1234","red"))
stopifnot(identical(col2rgb(1:4, TRUE),col2rgb(c("#11223344","red","#1234","red"),"T")))
palette(c("#ab00","red"))
stopifnot(identical(palette(),c("transparent","red")),
          identical(col2rgb(1:2,TRUE),col2rgb(c("#AB00","red"),TRUE)))
msg <- function(x) tryCatch(x,error=function(e)conditionMessage(e))
for (z in list(0L,"0",factor("0"),c(1,0))) stopifnot(identical(msg(col2rgb(z)),"numerical color values must be positive"))
for (a in list(NA,NULL,logical(),"t")) stopifnot(identical(msg(col2rgb("red",a)),"invalid 'alpha' value"))
stopifnot(identical(msg(col2rgb(-2.7)),"numerical color values must be >= 0, found -2"),
          identical(msg(col2rgb(TRUE)),"invalid color name 'TRUE'"),
          identical(msg(col2rgb("#zzz")),"invalid hex digit in 'color' or 'lty'"),
          identical(msg(col2rgb("#12345")),"invalid RGB specification"),
          identical(msg(col2rgb("1x")),'invalid color specification "1x"'))
"##).unwrap();
}

#[test]
fn native_color_matrix_checks_allocation_before_reserving() {
    let mut session = Session::try_new().expect("initialize session");
    session.eval_script("x <- rep('blue', 10000L)").unwrap();
    session.heap.limits.memory_cap_bytes = Some(session.heap.payload_bytes() + 120000);
    let error = session
        .eval_script(".Call(grDevices:::C_col2rgb,x,TRUE)")
        .unwrap_err();
    assert!(
        error.to_string().contains("memory limit exceeded"),
        "{error}"
    );
    assert!(!session.heap.limits.memory_cap_tripped);
    assert_eq!(session.eval_script("1L").unwrap(), "[1] 1\n");
}
