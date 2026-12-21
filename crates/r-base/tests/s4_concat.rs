#![forbid(unsafe_code)]
use r_base::session::Session;
#[test]
fn default_concatenation_uses_formal_objects_underlying_storage() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"local({
setClass("ConcatNumeric",contains="numeric")
n <- new("ConcatNumeric",c(2,4))
setClass("ConcatList",contains="list")
l <- new("ConcatList",list(2,4))
setClass("ConcatSlot",slots=c(val="integer"))
x <- new("ConcatSlot",val=1L)
e <- new.env()
stopifnot(identical(c(n),c(2,4)),identical(c(n,list(a=3L)),list(2,4,a=3L)),
          identical(c(y=l,a=1:2),list(y1=2,y2=4,a1=1L,a2=2L)),
          identical(c(x,list(.xData=e)),list(x,.xData=e)),
          identical(c(x,NULL),list(x)), identical(c(y=x,a=1:2),list(y=x,a1=1L,a2=2L)),
          identical(c(e,emptyenv()),list(e,emptyenv())))
})"#,
        )
        .unwrap();
}
