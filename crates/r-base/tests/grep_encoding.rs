#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn grep_validates_marked_input_before_matching_and_preserves_factor_bytes() {
    Session::try_new().expect("initialize session").eval_script(r##"
x <- c("e", "\xe7")
Encoding(x) <- "UTF-8"
x <- factor(c(1, 1, 2), c(1, 2), x)
tools::assertWarning(grep("e", x, fixed = TRUE))
stopifnot(identical(charToRaw(levels(x)[2L]),as.raw(231)),
          identical(tryCatch(grep("e", x, fixed=TRUE),warning=conditionMessage), "input string 2 is invalid UTF-8"))
s <- c("e", "e\xe7", "e\xe8", NA_character_)
Encoding(s) <- "UTF-8"
stopifnot(identical(grepl("e", s, fixed=TRUE, useBytes=TRUE),c(TRUE,TRUE,TRUE,FALSE)),
          identical(grep(s[2],s,fixed=TRUE,useBytes=TRUE),2L),
          identical(suppressWarnings(grepl("e",s,perl=TRUE)),c(TRUE,FALSE,FALSE,FALSE)),
          identical(tryCatch(grep(s[2],s,fixed=TRUE),error=conditionMessage),"regular expression is invalid UTF-8"))
y <- factor(1:3, labels=s[1:3])
stopifnot(identical(charToRaw(levels(y)[2]),as.raw(c(101,231))),
          identical(charToRaw(levels(y)[3]),as.raw(c(101,232))))
warnings_seen <- character()
stopifnot(identical(withCallingHandlers(grep("e", rep(s[2],8), fixed=TRUE),
    warning=function(w) {
      invisible(gc())
      warnings_seen <<- c(warnings_seen,conditionMessage(w))
      invokeRestart("muffleWarning")
    }), integer()),
    identical(warnings_seen, paste("input string",1:5,"is invalid UTF-8")))
"##).unwrap();
}
