#![forbid(unsafe_code)]
use r_base::session::Session;
#[test]
fn substitution_validates_marked_inputs_in_gnu_order() {
    Session::try_new().expect("initialize session").eval_script(r#"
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

#[test]
fn substitution_marks_translated_results_and_keeps_unmatched_encodings() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
x <- sub("a", "\u00e4", c("a", "b"))
stopifnot(identical(Encoding(x), c("UTF-8", "unknown")))
x <- sub("b", "\u00f6", x)
stopifnot(identical(Encoding(x), c("UTF-8", "UTF-8")))
latin <- rawToChar(as.raw(228L))
Encoding(latin) <- "latin1"
y <- gsub("a", latin, c("aa", latin, NA_character_), fixed=TRUE)
stopifnot(identical(Encoding(y), c("UTF-8", "latin1", "unknown")),
          identical(charToRaw(y[1]), as.raw(c(195,164,195,164))),
          identical(Encoding(gsub("(.)", "\\1\\1", x)), Encoding(x)),
          identical(Encoding(sub(x[1], "a", x)), c("unknown", "UTF-8")),
          identical(Encoding(sub("a", x[1], "a", useBytes=TRUE)), "unknown"))
"#,
        )
        .unwrap();
}
