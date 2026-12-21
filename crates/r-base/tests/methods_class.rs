#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn methods_uses_its_s3_warning_and_enumerates_s4_environments() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
stopifnot(identical(gsub("([.[])", "X\\1Y", ".ab["),"X.YabX[Y"),
          identical(gsub("([[:digit:]])","<\\1>","x42"),"x<4><2>"))
e <- list2env(list(a=1L,b=2L,.hidden=3L))
stopifnot(identical(lapply(e,identity),as.list(e)))
warnings <- character()
mc <- withCallingHandlers(methods(class = class(ordered(4:1))),
  warning=function(w){
    stopifnot(identical(conditionCall(w)[[1L]],quote(.S3methods)))
    warnings <<- c(warnings,conditionMessage(w))
    invokeRestart("muffleWarning")
  })
stopifnot(identical(warnings,"'class' is of length > 1; only the first element will be used"),
          is.character(mc),inherits(mc,"MethodsFunction"),is.data.frame(attr(mc,"info")))
"#,
        )
        .unwrap();
}
