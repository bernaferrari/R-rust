#![forbid(unsafe_code)]
use r_base::session::Session;
#[test]
fn scalar_vector_modes_and_dispatch_match_gnu() {
    let mut session = Session::try_new().expect("initialize session");
    session.heap.io.native_encoding = r_core::locale::NativeEncoding::Utf8;
    session.eval_script(r#"
for(m in list(NULL,TRUE,1L,NA_character_,character(),c("integer","raw"), "real","single","bogus")) {
 stopifnot(identical(tryCatch(as.vector(1L,mode=m),error=conditionMessage),"invalid 'mode' argument"))
}
k <- 0L
as.vector.mine <- function(x,mode) {
 stopifnot(identical(k,11L), identical(substitute(mode),"integer"))
 c(mode,mode)
}
value <- as.vector({k<-k+1L;structure(1,class="mine")},{invisible(gc());k<-k+10L;"integer"})
stopifnot(identical(value,c("integer","integer")),identical(k,11L))
x <- structure(c(a=2L,b=3L), marker="m")
y <- as.vector(x,"integer")
stopifnot(identical(y,2:3),identical(as.integer(x),y),identical(names(x),c("a","b")),
          identical(attr(x,"marker"),"m"),identical(as.vector(x,"pairlist"),pairlist(a=2L,b=3L)))
f <- as.vector(pairlist(x=1,quote(x+1)),"function")
g <- as.vector(pairlist("y",quote(y+1)),"closure")
stopifnot(identical(f(),2),identical(g(3),4),identical(as.vector(NULL,"expression"),expression(NULL)))
s<-rawToChar(as.raw(c(233,255)))
stopifnot(identical(charToRaw(as.character(as.name(s))),as.raw(c(233,255))))
Encoding(s)<-"latin1"
stopifnot(identical(charToRaw(as.character(as.vector(s,"name"))),as.raw(c(195,169,195,191))),
 identical(as.symbol(s),as.name(s)))
Encoding(s)<-"bytes"
stopifnot(identical(tryCatch(as.name(s),error=conditionMessage),'translating strings with "bytes" encoding is not allowed'),
 identical(tryCatch(as.name(strrep("a",10001L)),error=conditionMessage),"variable names are limited to 10000 bytes"))
"#).unwrap();
}
