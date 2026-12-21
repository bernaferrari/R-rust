#![forbid(unsafe_code)]
use r_base::session::Session;
#[test]
fn s4_nested_dispatch() {
    Session::try_new().expect("initialize session").eval_script(r#"
setClass("MultiBase",slots=c(x="integer"))
setClass("MultiMid",contains="MultiBase")
setClass("MultiLeaf",contains="MultiMid")
a <- new("MultiBase",x=1L)
b <- new("MultiMid",x=2L)
z <- new("MultiLeaf",x=3L)
events <- character()
note <- function(e) events <<- c(events,e)
invisible(setGeneric("chain",function(x,n) standardGeneric("chain")))
helper <- function(x,n) chain(x,n)
invisible(setMethod("chain","MultiBase",function(x,n) {
 on.exit(note("base exit")); note("base")
 gc()
 if(n>0L) return(helper(z,n-1L))
 x@x
}))
invisible(setMethod("chain","MultiMid",function(x,n) {
 on.exit(note("mid exit")); note("mid")
 return(10L+callNextMethod())
}))
invisible(setMethod("chain","MultiLeaf",function(x,n) {
 on.exit(note("leaf exit")); note("leaf")
 return(100L+callNextMethod())
}))
stopifnot(identical(helper(z,1L),223L),
          identical(events,c("leaf","mid","base","leaf","mid","base",
                             "base exit","mid exit","leaf exit","base exit","mid exit","leaf exit")))
invisible(setGeneric("recur",function(x,n) standardGeneric("recur")))
invisible(setMethod("recur","MultiBase",function(x,n) if (n>0L) recur(x,n-1L) else 5L))
old <- options(expressions=40L)
failure <- tryCatch(recur(z,80L),error=conditionMessage)
options(old)
stopifnot(identical(failure,"evaluation nested too deeply: infinite recursion / options(expressions=)?"),
          identical(recur(z,1L),5L))
"#).unwrap();
}
