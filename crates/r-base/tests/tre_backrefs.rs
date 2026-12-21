#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn tre_references_match_exact_capture_text_and_keep_the_longest_span() {
    let mut session = Session::try_new().expect("initialize session");
    session.heap.io.native_encoding = r_core::locale::NativeEncoding::Utf8;
    session
        .eval_script(
            r#"
span <- function(p,x,...) {
    m <- regexpr(p,x,...)
    c(as.integer(m),attr(m,"match.length"))
}
stopifnot(identical(span("(a|aa)\\1","aaaa"),c(1L,4L)),
          identical(span("(a|ab)\\1b","ababb"),c(1L,5L)),
          identical(span("(a)?b\\1","b"),c(1L,1L)),
          identical(span("(?i)(a)\\1",c("AA","aA","aa")),c(1L,-1L,1L,2L,-1L,2L)),
          identical(span("(a)\\1", "aA",ignore.case=TRUE),c(-1L,-1L)),
          identical(span("(?:x)(a)(b)\\2\\1", "z xabba"),c(3L,5L)),
          identical(span("^(.+)\\1$", "abcabc"),c(1L,6L)),
          identical(span("(.)\\1", "x\u00e9\u00e9"),c(2L,2L)),
          identical(span("(.)\\1", "x\u00e9\u00e9",useBytes=TRUE),c(-1L,-1L)),
          identical(span("(a*)*\\1","b"),c(1L,0L)),
          identical(span("(a)\\1","a1"),c(-1L,-1L)))
m <- gregexpr("(a|aa)\\1","aaaa aa aaaa")[[1L]]
stopifnot(identical(as.integer(m),c(1L,6L,9L)),
          identical(attr(m,"match.length"),c(4L,2L,4L)))
check <- function(p,x) {
    m <- regexpr(p,x)
    c(as.integer(m),attr(m,"match.length"))
}
stopifnot(identical(check("(?i:(a))?b\\1",c("ab","Ab")),c(-1L,-1L,-1L,-1L)),
          identical(check("(a|A)?b\\1",c("ab","Ab")),c(-1L,2L,-1L,1L)),
          identical(check("(A|a)?b\\1",c("ab","Ab")),c(2L,-1L,1L,-1L)),
          identical(check("(.+)\\1",c("abba","abab")),c(-1L,1L,-1L,4L)),
          identical(check("(.)\\1","abba"),c(2L,2L)),
          identical(check("(a)?b\\1",c("ab","abb","aba")),c(-1L,2L,1L,-1L,1L,3L)),
          identical(check("(a*)(b*)\\1",c("bb","abba")),c(1L,1L,0L,4L)),
          identical(check("(a*)*\\1",c("a","aa","aaa")),c(1L,1L,1L,0L,2L,3L)))
stopifnot(identical(as.integer(regexpr("(a)?b\\1", c("ab","Ab","aAb"),ignore.case=TRUE)),c(2L,2L,3L)))
stopifnot(identical(grepl("(a)\\1", c("aa", "aA", "AA"), ignore.case = TRUE), c(TRUE, FALSE, TRUE)))
stopifnot(identical(grepl("(a)\\1", c("aa", "aA", "AA"), ignore.case = TRUE, perl = TRUE), c(TRUE, TRUE, TRUE)))
"#,
        )
        .unwrap();
}
