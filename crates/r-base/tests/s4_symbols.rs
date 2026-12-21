#![forbid(unsafe_code)]
use r_base::session::Session;
#[test]
fn installed_symbol_markers_survive_gc_and_stay_session_local() {
    let mut session = Session::try_new().expect("initialize session");
    session.eval_script(r#"local({
name <- function() as.name(paste0("symbol","_alias_",113L))
invisible(asS4(name()))
invisible(gc())
assign("symbol_alias_113",7L)
rm(list="symbol_alias_113")
invisible(gc())
x <- name()
y <- unserialize(serialize(x,NULL))
stopifnot(isS4(x),isS4(y),isS4(quote(symbol_alias_113)),identical(x,y))
for (expr in list(quote(attr(x,"tag")<-1L),quote(class(x)<-"A"),quote(attributes(x)<-list(note=1L)))) {
    why <- tryCatch(eval(expr),error=conditionMessage)
    stopifnot(identical(why,"cannot set an attribute on a 'symbol'"),isS4(x))
}
invisible(asS4(y,FALSE))
stopifnot(!isS4(x), !isS4(name()))
x <- asS4(x)
attr(x,"note") <- NULL
stopifnot(isS4(y))
attributes(x) <- NULL
stopifnot(!isS4(y))
invisible(asS4(y))
suppressWarnings(class(x) <- NULL)
stopifnot(!isS4(y))
})
invisible(asS4(quote(symbol_session_probe)))"#).unwrap();
    Session::try_new()
        .expect("initialize session")
        .eval_script("stopifnot(!isS4(quote(symbol_session_probe)))")
        .unwrap();
    session
        .eval_script("stopifnot(isS4(quote(symbol_session_probe)))")
        .unwrap();
}
