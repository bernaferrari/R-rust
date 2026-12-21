#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn locator_and_identify_observe_noninteractive_device_semantics() {
    let mut s = Session::try_new().expect("initialize session");
    s.eval_script(r#"
msg <- function(expr) tryCatch({force(expr);"success"},error=conditionMessage)
stopifnot(identical(msg(locator(1)), "plot.new has not been called yet"))
plot.new()
plot.window(0:1,0:1)
p <- .External2(graphics:::C_locator, {gc(); 3L}, "n")
stopifnot(identical(p, pairlist(rep(NA_real_,3),rep(NA_real_,3),0L)),is.null(locator(1)),
          identical(msg(locator(0)), "invalid number of points in locator()"),
          identical(msg(locator(1,type=5)), "invalid plot type"))
id <- function(...) identify(0:1,0:1,n=1,...)
stopifnot(identical(id(pos=TRUE,order=TRUE),list(ind=integer(),pos=integer(),order=integer())),
          identical(msg(id(offset=1L)), "incorrect argument type"),
          identical(msg(id(plot=NA)), "invalid 'plot' value"),
          identical(msg(id(tolerance=0)), "invalid 'tolerance' value"),
          identical(msg(id(labels=character())), "zero-length 'labels' specified"))
warn <- NULL
idx <- withCallingHandlers(id(labels=1:3),warning=function(w){gc();warn <<- conditionMessage(w); invokeRestart("muffleWarning")})
stopifnot(identical(idx,integer()),identical(warn,"more 'labels' than points"))
"#).unwrap();
    assert!(s.eval_script("locator(.Machine$integer.max)").is_err());
}
