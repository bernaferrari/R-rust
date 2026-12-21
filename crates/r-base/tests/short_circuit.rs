#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn logical_operators_validate_only_evaluated_arguments_like_gnu() {
    Session::try_new().expect("initialize session").eval_script(r#"
        err <- function(expr) tryCatch(expr,error=conditionMessage)
        stopifnot(identical(err(!"TRUE"),"invalid argument type"),
                  identical(err(!NULL),"invalid argument type"),
                  identical(!list(),logical()),
                  identical(!as.raw(c(0,1,255)),as.raw(c(255,254,0))))
        stopifnot(identical(err("TRUE" && TRUE),"invalid 'x' type in 'x && y'"),
                  identical(err(FALSE || list()),"invalid 'y' type in 'x || y'"),
                  identical(err(factor("y") && TRUE),"invalid 'x' type in 'x && y'"),
                  identical(err(TRUE && 1:2),"'length = 2' in coercion to 'logical(1)'"),
                  identical(err(c(TRUE,FALSE) || stop("not reached")),"'length = 2' in coercion to 'logical(1)'"),
                  !isTRUE(FALSE && stop("not reached")), TRUE || stop("not reached"),
                  is.na(integer() && TRUE), !isTRUE(NA && FALSE), NA || 1i)
        stopifnot(identical(err(regexec("a","a",perl="true")), "invalid argument type"),
                  identical(err(regexec("a","a",perl=c(TRUE,FALSE))),"'length = 2' in coercion to 'logical(1)'"),
                  identical(err(gregexec("a","a",perl="true")),"invalid 'x' type in 'x && y'"))
    "#).unwrap();
}
