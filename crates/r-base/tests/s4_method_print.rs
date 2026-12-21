#![forbid(unsafe_code)]
use r_base::session::Session;
#[test]
fn s4_method_print() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
setClass("FunctionObj",contains="function",slots=c(id="integer"))
f <- new("FunctionObj",function(x=1L) x+2L,id=3L)
text <- capture.output(print(f))
stopifnot(identical(text[1:3], c('new("FunctionObj", .Data = function (x = 1L) ',
                                'x + 2L, id = 3L)', 'attr(,"id")')))
setClass("PairRoot",slots=c(x="integer"))
setClass("PairMid",contains="PairRoot")
setClass("PairLeaf",contains="PairMid")
invisible(setGeneric("pairProbe",function(x,y) standardGeneric("pairProbe")))
invisible(setMethod("pairProbe",c("PairMid","PairRoot"),function(x,y) "left"))
invisible(setMethod("pairProbe",c("PairRoot","PairMid"),function(x,y) "right"))
z <- new("PairLeaf")
stopifnot(identical(suppressMessages(pairProbe(z,z)),"left"),
          identical(pairProbe(z,z),"left"))
m <- suppressMessages(selectMethod("pairProbe",c("PairLeaf","PairLeaf")))
stopifnot(identical(as.character(m@defined),c("PairMid","PairRoot")),
          identical(as.character(m@target),c("PairLeaf","PairLeaf")))
printed <- suppressMessages(capture.output(print(m)))
expected <- deparse(m,control=c("keepInteger","keepNA","niceNames"))
stopifnot(identical(head(printed,length(expected)),expected))
"#,
        )
        .unwrap();
}
