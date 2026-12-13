#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn nested_calls_restore_captures_and_definition_flags() {
    Session::new().eval_script(r#"
for (p in c("(?<A>a)(?<B>(?&A)b)(?&B)", "(a)((?1)b)(?2)", "(a)((?-2)b)(?-1)", "(?<A>a)(?<B>(?P>A)b)(?P>B)", "(?<A>a)(?<B>\\g<A>b)\\g<B>", "(?<A>a)(?<B>\\g'A'b)\\g'B'")) {
    x <- c("aabab","aaabb","aab","aababab","aabAb")
    stopifnot(identical(grepl(p,x,perl=TRUE),c(TRUE,FALSE,FALSE,TRUE,FALSE)))
    stopifnot(identical(as.integer(regexec(p,x[1],perl=TRUE)[[1]]),c(1L,1L,2L)))
    stopifnot(identical(sub(p,"<\\1,\\2>",x[1],perl=TRUE),"<a,ab>"))
}
p <- "(?<A>[az])(?<B>(?&A)b)(?<C>(?&B)c)(?&C)"
v <- "aabzbczbc"
stopifnot(identical(unname(regmatches(v,regexec(p,v,perl=TRUE))[[1]]),c(v,"a","ab","zbc")))
stopifnot(grepl("(?<B>(?&A)b)(?<A>a)(?&B)","abaab",perl=TRUE))
stopifnot(grepl("(?&B)(?<A>a)(?<B>(?&A)b)","abaab",perl=TRUE))
stopifnot(identical(grepl("(?i:(?<A>a))(?<B>(?&A)b)(?&B)",c("aAbAb","aabAb","aABAB"),perl=TRUE),c(TRUE,TRUE,FALSE)))
stopifnot(identical(grepl("(?<A>a)(?i:(?<B>(?&A)b))(?&B)",c("aaBaB","aAbab","aabAB"),perl=TRUE),c(TRUE,FALSE,FALSE)))
p <- "(?<A>(?<z>a|z))(?<B>(?&A)b)(?&B)+"
v <- "aabzbab"
stopifnot(identical(unname(regmatches(v,regexec(p,v,perl=TRUE))[[1]]),c(v,"a","a","ab")))
"#).unwrap();
}
