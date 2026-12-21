#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn tre_noncapturing_groups_scope_repeats_and_preserve_capture_numbers() {
    let mut session = Session::try_new().expect("initialize session");
    session.heap.io.native_encoding = r_core::locale::NativeEncoding::Utf8;
    session
        .eval_script(
            r#"
stopifnot(grepl("(?:a)b", "ab"),
          identical(as.integer(regexpr("(?:ab)+b","abab")), c(-1L)),
          identical(as.integer(regexpr("(?:ab|a)b","ab")),1L),
          identical(attr(regexpr("(?:ab){2}","abab"),"match.length"),4L),
          identical(grepl("^(?:a(?:b|c)){2}$",c("abac","a","ab","acac")),
                    c(TRUE,FALSE,FALSE,TRUE)),
          identical(gsub("(?:a|b)([0-9])", "<\\1>", "a1 b2"), "<1> <2>"),
          identical(as.integer(regexec("(?:abc)?(def)","abcdef")[[1L]]),c(1L,4L)))
"#,
        )
        .unwrap();
}

#[test]
fn tre_gregexec_counts_utf8_positions_with_optional_context() {
    // GNU tests/utf8-regex.R: the full match includes optional context
    // while the two numbered captures cover only letters and digits.
    let mut session = Session::try_new().expect("initialize session");
    session.heap.io.native_encoding = r_core::locale::NativeEncoding::Utf8;
    session
        .eval_script(
            r#"
p <- "(?:.* )?([[:alpha:]\u00e9\u00d6]+)([[:digit:]]+)(?: .*)?"
x <- c("Test: A1-BC23 boo","H\u00e9320+W\u00d641")
m <- gregexec(p,x)
b <- gregexec(p,x,useBytes=TRUE)
stopifnot(identical(as.integer(m[[1L]]),c(1L,7L,8L,10L,10L,12L)),
          identical(as.integer(attr(m[[1L]],"match.length")),c(8L,1L,1L,8L,2L,2L)),
          identical(as.integer(m[[2L]]),c(1L,1L,3L,7L,7L,9L)),
          identical(as.integer(b[[2L]]),c(1L,1L,4L,8L,8L,11L)))
"#,
        )
        .unwrap();
}

#[test]
fn tre_position_errors_distinguish_wide_ascii_and_byte_paths() {
    let mut session = Session::try_new().expect("initialize session");
    session.heap.io.native_encoding = r_core::locale::NativeEncoding::Utf8;
    session
        .eval_script(
            r#"
first <- function(expr) tryCatch(expr, warning=conditionMessage, error=conditionMessage)
p <- "(?<a>a)"
wide <- "invalid regular expression, reason 'Invalid regexp'"
narrow <- "TRE pattern compilation error 'Invalid regexp'"
stopifnot(identical(first(regexpr(p,"\u00e9")),wide),
          identical(first(gregexpr("(?<a>\u00e9)","a")),wide),
          identical(first(gregexec(p,c("a","\u00e9"))),wide),
          identical(first(regexpr(p,"a")),narrow),
          identical(first(gregexpr(p,"\u00e9",useBytes=TRUE)),narrow))
"#,
        )
        .unwrap();
}
