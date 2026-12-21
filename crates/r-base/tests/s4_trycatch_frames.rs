#![forbid(unsafe_code)]
use r_base::session::Session;
#[test]
fn s4_trycatch_frames() {
    Session::try_new().expect("initialize session").eval_script(r#"
setClass("ContextRoot", slots=c(value="integer"))
setClass("ContextChild", contains="ContextRoot")
invisible(setGeneric("contextProbe", function(x) standardGeneric("contextProbe")))
invisible(setMethod("contextProbe", "ContextRoot", function(x) {
    calls <- sys.calls()
    list(depth=sys.nframe(), parent=sys.parent(), heads=vapply(calls,function(call) as.character(call[[1L]]),""),
         target=as.character(.target), defined=as.character(.defined))
}))
x <- new("ContextChild",value=5L)
helper <- function(x) contextProbe(x)
one <- tryCatch(contextProbe(x),error=conditionMessage)
two <- tryCatch(helper(x),error=conditionMessage,warning=conditionMessage)
prefix <- c("tryCatch","tryCatchList","tryCatchOne","doTryCatch")
stopifnot(identical(one$heads,c(prefix,"contextProbe","contextProbe")),
          identical(two$heads,c(prefix,prefix[-1L],"helper","contextProbe","contextProbe")),
          one$depth==6L,one$parent==0L,two$depth==10L,two$parent==8L,
          identical(one$target,"ContextChild"),identical(one$defined,"ContextRoot"))
events <- character()
note <- function(v) events <<- c(events,v)
f <- function() {
    on.exit(note("exit"))
    tryCatch({gc();return(1L)},error=function(e) 2L,finally=note("finally"))
    3L
}
stopifnot(identical(f(),1L),identical(events,c("finally","exit")))
stopifnot(identical(tryCatch(tryCatch(stop("inner"),error=function(e)stop("handler")),
                             error=conditionMessage), "handler"))
visited <- integer()
for(i in 1:5) {
    tryCatch({if(i==2)next; if(i==4)break; visited <- c(visited,i)},error=stop)
}
stopifnot(identical(visited,c(1L,3L)))
"#).unwrap();
}
