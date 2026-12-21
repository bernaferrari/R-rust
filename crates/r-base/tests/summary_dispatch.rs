#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn summary_s3_calls_and_promises_receive_evaluated_arguments_and_exact_trailing_flag() {
    Session::try_new().expect("initialize session").eval_script(r#"
Summary.probe <- function(..., na.rm=FALSE) {
  invisible(gc())
  call <- sys.call()
  stopifnot(identical(call[[1L]], quote(Summary.probe)),
            identical(call[[2L]], x), !missing(na.rm),
            identical(substitute(na.rm), na.rm),
            identical(call[[length(call)]], na.rm),
            identical(names(call)[length(call)], "na.rm"))
  list(list(...), na.rm)
}
x <- structure(1:3, class="probe")
flag <- TRUE
n <- 0L
stopifnot(identical(any(x), list(list(x), FALSE)),
          identical(all(na.rm=flag, x, left=4), list(list(x, left=4), TRUE)),
          identical(sum(x, left={n <<- n+1L; n}, na.rm=flag, right=6), list(list(x, left=1L, right=6), TRUE)),
          n == 1L,
          identical(range(x, na.r=TRUE), list(list(x, na.r=TRUE), FALSE)),
          identical(prod(x, na.rm=NULL), list(list(x), NULL)))
msg <- tryCatch(sum(1L, na.rm=TRUE, na.rm=FALSE),error=conditionMessage)
stopifnot(identical(msg, 'formal argument "na.rm" matched by multiple actual arguments'))
"#).unwrap();
}

#[test]
fn summary_s4_preserves_primitive_head_and_dispatches_after_moving_na_rm() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
library(methods)
setClass("BooleanProbe",contains="logical")
setMethod("Summary","BooleanProbe",function(x,...,na.rm=FALSE) {
    invisible(gc())
    call <- sys.call()
    stopifnot(!missing(na.rm), identical(substitute(x), x),
              identical(substitute(na.rm), na.rm),
              identical(call[[2L]], x),
              identical(call[[length(call)]], na.rm),
              identical(names(call)[length(call)], "na.rm"))
    list(call[[1L]], list(...), na.rm)
})
x <- new("BooleanProbe",c(TRUE,NA))
flag <- TRUE
stopifnot(identical(any(x), list(quote(any), list(), FALSE)),
          identical(any(na.rm=flag,x,left=2), list(quote(any), list(left=2), TRUE)),
          identical(sum(x,na.rm=flag,right=3), list(quote(sum), list(right=3), TRUE)))
"#,
        )
        .unwrap();
}

#[test]
fn summary_direct_s4_method_quick_matches_positional_class_before_formals() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
library(methods)
setClass("TaggedProbe",contains="logical")
setMethod("any","TaggedProbe",function(x,...,na.rm=FALSE) {
    invisible(gc())
    list(missing(x), names(list(...)), missing(na.rm), na.rm)
})
x <- new("TaggedProbe", c(TRUE, NA))
stopifnot(identical(any(foo=x), list(TRUE, "foo", FALSE, FALSE)),
          identical(any(na.rm=x), list(TRUE, NULL, FALSE, x)),
          identical(any(FALSE,x=x), list(FALSE, NULL, FALSE, FALSE)),
          identical(any(na.rm=TRUE, x), list(FALSE, NULL, FALSE, TRUE)),
          identical(any(FALSE,FALSE,x=x), TRUE),
          identical(any(FALSE, TRUE), TRUE))
"#,
        )
        .unwrap();
}

#[test]
fn summary_inherited_s4_methods_keep_named_matching_and_first_two_pretest() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
library(methods)
setClass("TaggedProbe",contains="logical")
setMethod("Summary","TaggedProbe",function(x,...,na.rm=FALSE) "group")
x <- new("TaggedProbe", c(TRUE, NA))
stopifnot(identical(any(x), "group"),
          identical(any(foo=x), TRUE),
          identical(any(FALSE, x=x), "group"),
          identical(any(FALSE, FALSE, x=x), TRUE),
          identical(any(FALSE, x), TRUE),
          identical(all(FALSE, x), FALSE))
"#,
        )
        .unwrap();
}

#[test]
fn summary_method_removal_restores_default_and_other_groups_keep_unevaluated_expressions() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
library(methods)
setClass("FlagBox",contains="logical")
z <- new("FlagBox", c(TRUE, NA))
stopifnot(identical(any(z), TRUE), identical(all(z), NA), identical(all(z,na.rm=TRUE), TRUE))
setMethod("any","FlagBox",function(x,...,na.rm=FALSE) "tagged")
stopifnot(identical(any(z), "tagged"), identical(all(z), NA), identical(any(FALSE, z), TRUE))
invisible(removeMethod("any", "FlagBox"))
stopifnot(identical(any(z), TRUE), identical(all(z), NA))
setClass("NumberBox",contains="numeric")
y <- new("NumberBox",2)
setMethod("Math","NumberBox",function(x) substitute(x))
setMethod("Ops",c("NumberBox","numeric"),function(e1,e2) list(substitute(e1),substitute(e2)))
a <- 3
stopifnot(identical(log(y),quote(y)),identical(y + a,list(quote(y),quote(a))))
"#,
        )
        .unwrap();
}
