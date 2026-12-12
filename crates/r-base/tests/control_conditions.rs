#![forbid(unsafe_code)]
use r_base::session::Session;
#[test]
fn control_conditions_and_while_test_jumps_match_gnu() {
    Session::new().eval_script(r#"
check <- function(x, expected) {
    yes <- quote(1L)
    no <- quote(0L)
    direct <- tryCatch(if(x) 1L else 0L,error=conditionMessage)
    indirect <- tryCatch(do.call("if",list(quote(x),yes,no)),error=conditionMessage)
    out <- 0L
    directWhile <- tryCatch({ while(x) {out <- 1L; break}; out },error=conditionMessage)
    out <- 0L
    indirectWhile <- tryCatch({ do.call("while",list(quote(x),quote({out <- 1L; break}))); out },error=conditionMessage)
    stopifnot(identical(direct,expected),identical(indirect,expected),
              identical(directWhile,expected),identical(indirectWhile,expected))
}
for(x in list(NULL,logical(),complex(),list(),new.env())) check(x,"argument is of length zero")
for(x in list(c(TRUE,FALSE),list(1L,2L),quote(a+b))) check(x,"the condition has length > 1")
for(x in list(NA_integer_,NA_real_,NA_complex_,NaN,NA_character_,"bad",list(TRUE)))
    check(x,"argument is not interpretable as logical")
check(NA,"missing value where TRUE/FALSE needed")
for(x in list(1i,1+0i,"True",as.raw(1L))) check(x,1L)
for(x in list(0i,"F",as.raw(0L))) check(x,0L)
n <- 0L
while ({n<-n+1L;if(n<3L) next; FALSE}) stop("wrong body")
stopifnot(n==3L)
do.call("while",list(quote({break;TRUE}),quote(stop("wrong body"))))
n <- 0L
repeat {
    n <- n+1L
    while ({break;FALSE}) stop("wrong body")
    if(n==2L) break
}
stopifnot(n==2L)
stopifnot(identical(tryCatch(for(i in new.env()) NULL,error=conditionMessage),
                    "invalid for() loop sequence"))
"#).unwrap();
}
