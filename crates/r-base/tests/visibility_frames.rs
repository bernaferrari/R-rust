#![forbid(unsafe_code)]
use r_base::session::Session;
#[test]
fn visibility_frames() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
probe <- function() {
    calls <- sys.calls()
    c(sys.nframe(), sys.parent(), vapply(calls, function(cl) as.character(cl[[1L]]), ""))
}
v <- withVisible(probe())
stopifnot(identical(v,list(value=c("2","0","withVisible","probe"),visible=TRUE)))
f <- function() withVisible(tryCatch(stop("test"),error=function(e) {
    invisible(c(sys.nframe(),sys.parent(),conditionMessage(e)))
}))
w <- f()
stopifnot(identical(w,list(value=c("6","5","test"),visible=FALSE)))
early <- function() {withVisible(return(5L));0L}
stopifnot(identical(early(),5L), !withVisible(while(FALSE)1)$visible,
          !withVisible(x <- 5L)$visible, identical(x,5L), withVisible(invisible(1))$value == 1)
"#,
        )
        .unwrap();
}
