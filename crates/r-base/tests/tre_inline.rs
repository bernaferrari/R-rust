#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn tre_inline_options_are_lexical_and_comments_do_not_consume_input() {
    let mut session = Session::try_new().expect("initialize session");
    session.heap.io.native_encoding = r_core::locale::NativeEncoding::Utf8;
    session
        .eval_script(
            r#"
span <- function(p,x,i=FALSE) {
    m <- regexpr(p,x,ignore.case=i)
    c(as.integer(m),attr(m,"match.length"))
}
stopifnot(identical(span("(?i:a)b",c("AB","Ab","aB","ab")),c(-1L,1L,-1L,1L,-1L,2L,-1L,2L)),
          identical(span("(?i)a(?-i)b","Ab"),c(1L,2L)),
          identical(span("(?-i:a)b","AB",TRUE), c(-1L,-1L)),
          identical(span("(?i:\u00e9|\u00e9\u00e9)","\u00c9\u00c9"),c(1L,2L)),
          identical(span("(?i:[[:upper:]])","a"),c(1L,1L)),
          identical(span("a(?#text[]*)b", "zab"),c(2L,2L)),
          identical(span("(?U)a+","aaa"),c(1L,1L)),
          identical(span("(?U)a+?","aaa"),c(1L,3L)),
          identical(span("(?U)a?","aaa"),c(1L,0L)),
          identical(span("(?n).", "\nx"),c(2L,1L)),
          identical(as.integer(gregexpr("(?i:a|aa)", "aaBaa")[[1L]]),c(1L,4L)))
x <- c("a","A","b","B","\u00e9","\u00c9")
positions <- function(p,x,i=FALSE) as.integer(regexpr(p,x,ignore.case=i))
stopifnot(identical(positions("(?i:[[:upper:]])",c("a","A")),c(1L,1L)),
          identical(positions("(?i:[[:upper:]])",x),c(-1L,1L,-1L,1L,-1L,1L)),
          identical(positions("(?i:[a[:upper:]])",x),c(1L,1L,-1L,1L,-1L,1L)),
          identical(positions("(?-i:[[:upper:]])",x,TRUE),rep(1L,6L)),
          identical(positions("(?i)([[:upper:]])\\1",c("aa","AA","\u00e9\u00e9")),c(-1L,1L,-1L)))
m <- function(p) attr(regexpr(p,"aaaaaa"),"match.length")
stopifnot(identical(m("(?U)a{1,3}"),1L),
          identical(m("(?U:a{1,3})"),1L),
          identical(m("(?U)a{1,3}?"),3L),
          identical(m("a{1,3}?"),1L),
          identical(m("(?U)a{1,3}a"),2L),
          identical(m("(?U)a{1,3}?a"),4L))
"#,
        )
        .unwrap();
}
