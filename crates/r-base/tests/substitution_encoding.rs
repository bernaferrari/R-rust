#![forbid(unsafe_code)]
use r_base::session::Session;
#[test]
fn substitution_validates_marked_inputs_in_gnu_order() {
    Session::new().eval_script(r#"
        bad <- rawToChar(as.raw(c(97,255)))
        Encoding(bad) <- "UTF-8"
        check <- function(expr, expected) {
            seen <- NULL
            msg <- tryCatch(withCallingHandlers(expr,warning=function(w) {
                invisible(gc())
                seen <<- conditionMessage(w)
                invokeRestart("muffleWarning")
            }), error=conditionMessage)
            stopifnot(identical(seen,"unable to translate 'a<ff>' to a wide string"),
                      identical(msg,expected))
        }
        check(gsub("z","X",c("valid",bad)),"input string 2 is invalid")
        check(sub(bad,"X","a"),"'pattern' is invalid")
        check(gsub("a",bad,"a"),"'replacement' is invalid")
        stopifnot(identical(tryCatch(sub("z","X",bad,fixed=TRUE),error=conditionMessage),"input string 1 is invalid UTF-8"),
                  identical(tryCatch(gsub("a","X",bad,perl=TRUE),error=conditionMessage),"input string 1 is invalid UTF-8"),
                  is.na(gsub(NA_character_,bad,bad)))
        Encoding(bad) <- "bytes"
        z <- sub("a","X",bad)
        stopifnot(identical(Encoding(z),"bytes"),identical(charToRaw(z),as.raw(c(88,255))))
    "#).unwrap();
}
