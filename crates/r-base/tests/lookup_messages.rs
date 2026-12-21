#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn lookup_errors_bound_the_message_but_preserve_the_symbol() {
    Session::try_new().expect("initialize session").eval_script(r#"
        lookup <- function(expr) {
            .Internal(seterrmessage("seed"))
            result <- tryCatch(expr, error=function(error) error)
            stopifnot(identical(geterrmessage(),"seed"))
            result
        }
        for (kind in c("var","fn","arg")) {
            prefix <- switch(kind,var="object '",fn='could not find function "',arg='argument "')
            for (gap in 0:2) {
                ascii <- strrep("a",8191L - nchar(prefix,"bytes") - gap)
                name <- paste0(ascii,"本")
                want <- paste0(prefix,ascii)
                if (kind == "arg") {
                    forceArg <- as.function(c(setNames(alist(x=),name),list(as.name(name))))
                    getArg <- as.function(c(setNames(alist(x=),name),list(call("get",name))))
                    a <- lookup(forceArg())
                    b <- lookup(getArg())
                    stopifnot(inherits(a,"evalError"),inherits(b,"getMissingError"),
                              identical(conditionMessage(a),want),identical(conditionMessage(b),want))
                } else {
                    x <- as.name(name)
                    e <- lookup(eval(if (kind == "fn") as.call(list(x)) else x))
                    stopifnot(inherits(e,"objectNotFoundError"),identical(e$name,x),
                              identical(conditionMessage(e),want))
                }
            }
        }
        x <- as.name(strrep("x",8182L))
        stopifnot(identical(conditionMessage(lookup(eval(x))),paste0("object '",as.character(x),"'")))
    "#).unwrap();
}
