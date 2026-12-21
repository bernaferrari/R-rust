#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn internal_method_call() {
    Session::try_new().expect("initialize session")
        .eval_script(
            r##"
rep.int.apple <- function(x,times) list(sys.call(),match.call(),substitute(x),substitute(times),sys.parent(),sys.nframe())
obj <- structure(1:2,class="apple")
wrapped <- rep.int(times=3L,x=obj)
direct <- .Internal(rep.int(obj,4L))
stopifnot(identical(wrapped,list(quote(rep.int.apple(x,times)),quote(rep.int.apple(x=x,times=times)),obj,3L,1L,3L)),
          identical(direct,list(quote(rep.int.apple(obj,4L)),quote(rep.int.apple(x=obj,times=4L)),obj,4L,0L,2L)))
rep.apple <- rep.int.apple
rm(rep.int.apple)
fallback <- rep.int(obj, 5L)
stopifnot(identical(fallback,list(quote(rep.apple(x,times)),quote(rep.apple(x=x,times=times)),obj,5L,1L,3L)))
rep.int.apple <- function(x,times) {
    invisible(gc())
    stopifnot(identical(.GenericDefEnv, baseenv()), identical(.Group, ""),
              identical(parent.frame(), .GenericCallEnv),
              identical(typeof(sys.function(-1)), "builtin"),
              identical(parent.env(sys.frame(-1)), parent.frame()))
    stop("method failed")
}
failure <- tryCatch(rep.int(obj, 2L),error=identity)
stopifnot(identical(conditionMessage(failure),"method failed"),sys.nframe()==0L)
"##,
        )
        .unwrap();
}
