#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn raw_coercion_strips_names_and_keeps_warning_order() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
stopifnot(identical(as.vector(0, "raw"), as.raw(0)),
          identical(as.vector(1:3,"raw"), as.raw(c(1,2,3))),
          identical(as.vector(list(a="1", b=2L),"raw"), as.raw(1:2)),
          identical(as.raw(c(-0.75,255.99)), as.raw(c(0,255))),
          identical(as.raw(NULL),raw(0)),
          identical(tryCatch(as.vector(list(1:2),"raw"),error=conditionMessage),
                    "'list' object cannot be coerced to type 'raw'"),
          identical(tryCatch(formatC(as.raw(27)),error=conditionMessage),"unsupported type "))
warnings_seen <- character()
bytes <- withCallingHandlers(as.vector(c("bad", "12", "256", NA), "raw"),
   warning=function(w){
       warnings_seen <<- c(warnings_seen, conditionMessage(w))
       invisible(gc())
       invokeRestart("muffleWarning")
   })
stopifnot(identical(warnings_seen, c("NAs introduced by coercion",
             "out-of-range values treated as 0 in coercion to raw")),
          identical(bytes, as.raw(c(0,12,0,0))))
 "#,
        )
        .unwrap();
}
