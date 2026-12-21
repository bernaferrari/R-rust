#![forbid(unsafe_code)]

use r_base::session::Session;
use r_core::locale::NativeEncoding;

fn check(script: &str, expected: &str) -> Result<(), String> {
    let mut session = Session::try_new().map_err(|err| err.to_string())?;
    session.heap.io.native_encoding = NativeEncoding::Utf8;
    let out = session
        .eval_script(script)
        .map_err(|err| format!("{err:?}"))?;
    assert_eq!(out, expected);
    Ok(())
}

#[test]
fn capture_connections_and_split_sink_layers() {
    check(
        r#"report <- function(expr)tryCatch(expr,error=function(e)conditionMessage(e))
dput(capture.output({cat("a");cat("b\nc");42}))
dput(capture.output(cat(sink.number(), "\n")))
dput(capture.output(cat("hello"),type="out"))
dput(capture.output(message("hello"),type="m"))
dput(report(capture.output(message("hello"),type="message",split=TRUE)))
dput(report(capture.output(1,type="bad")))
dput(report(capture.output(1,file=1L)))
dput(report(capture.output(1,file=FALSE)))
dput(report(capture.output(1,split=NA)))
dput(report(capture.output(1,append=NA)))
f <- tempfile()
sink(f)
a <- capture.output({cat("a\n");cat(sink.number(),"\n")},split=TRUE)
sink()
dput(a);dput(readLines(f))
b <- capture.output({cat("before\n");sink(f);cat("inner\n");sink();cat("after\n")})
dput(b);dput(readLines(f));dput(sink.number())
con <- file(f)
writeLines("prior",f)
capture.output({cat("suffix\n");cat(isOpen(con),"\n")},file=con,append=TRUE)
dput(readLines(f));dput(report(isOpen(con)))
con <- file(f,"w")
capture.output(cat("kept\n"),file=con)
dput(isOpen(con))
close(con)
dput(readLines(f))
con <- file(f,"r")
hit<-FALSE
dput(report(capture.output({hit<-TRUE;cat("fail\n")},file=con)))
dput(hit);close(con)
con<-textConnection("text","w")
capture.output(cat("foo\n"),file=con)
dput(isOpen(con));close(con);dput(text)
con<-rawConnection(raw(),"w")
capture.output(cat("foo\n"),file=con)
dput(rawConnectionValue(con));close(con)
con<-file(f,"w")
dput(sink.number("message"));sink(con,type="message")
message("msg")
s<-sink.number(type="message")
sink(type="message");close(con)
dput(s==as.integer(con));dput(readLines(f))
unlink(f)
"#,
        r#"c("ab", "c[1] 42")
"1 "
"hello"
"hello"
"cannot split the message connection"
"'arg' should be one of “output”, “message”"
"'file' must be NULL, a character string or a connection"
"'file' must be NULL, a character string or a connection"
"invalid 'split' argument"
"[1] 1"
c("a", "2 ")
c("a", "2 ")
c("before", "after")
"inner"
0L
c("prior", "suffix", "TRUE ")
"invalid connection"
TRUE
"kept"
"cannot write to this connection"
FALSE
TRUE
"foo"
as.raw(c(0x66, 0x6f, 0x6f, 0x0a))
2L
TRUE
"msg"
"#,
    )
    .expect("run capture probe");
}

#[test]
fn capture_error_cleanup_and_message_redirection() {
    check(
        r#"f <- tempfile()
fail <- function(expr)tryCatch(expr,error=function(e)conditionMessage(e))
a <- file(f)
dput(fail(capture.output({cat("partial\n");stop("fail")},file=a)))
dput(fail(isOpen(a)));dput(readLines(f));dput(sink.number())
a <- file(f,"w")
dput(fail(capture.output({cat("kept\n");stop("fail")},file=a)))
dput(isOpen(a));close(a);dput(readLines(f))
a <- file(f,"w")
capture.output(message("first"),type="message",file=a)
dput(isOpen(a));close(a);dput(readLines(f))
capture.output(message("second"),type="message",file=f,append=TRUE)
dput(readLines(f))
a <- capture.output({cat("one\n");b<-capture.output(cat("two\n"),split=TRUE);cat("three\n")})
dput(a); dput(b)
a <- file(f);sink(a);cat("deferred\n");sink();dput(isOpen(a));close(a)
dput(readLines(f))
a <- file(f,"w")
sink(a,type="message")
message("before")
b<-capture.output(message("captured"),type="message")
dput(sink.number("message"));close(a);dput(readLines(f));dput(b)
dput(fail(capture.output(1,type="message",split=TRUE)))
dput(sink.number("message"));dput(sink.number())
unlink(f)
"#,
        r#""fail"
"invalid connection"
"partial"
0L
"fail"
TRUE
"kept"
TRUE
"first"
c("first", "second")
c("one", "two", "three")
"two"
FALSE
"deferred"
2L
"before"
"captured"
"cannot split the message connection"
2L
0L
"#,
    )
    .expect("run capture probe");
}

#[test]
fn capture_binary_text_and_compressed_connections() {
    check(
        r#"report <- function(expr)tryCatch(expr,error=function(e)conditionMessage(e))
p<-tempfile()
con <- rawConnection(raw(),"wb")
capture.output({invisible(gc()); cat("a\nb\n")},file=con)
dput(rawConnectionValue(con));dput(isOpen(con))
close(con)
con<-textConnection("s","w")
capture.output({invisible(gc()); cat("txt\n")},file=con)
dput(s);dput(textConnectionValue(con));dput(isOpen(con))
close(con)
con <- gzfile(p,"wt")
capture.output(cat("first\n"),file=con)
dput(isOpen(con));close(con);dput(readLines(p))
con <- gzfile(p)
capture.output(cat("next\n"),file=con)
dput(report(isOpen(con)));dput(readLines(p))
con <- file(p,"w")
capture.output({cat("first\n");flush(con);dput(readLines(p))},file=con)
close(con)
dput(readLines(p));unlink(p)
"#,
        r#"as.raw(c(0x61, 0x0a, 0x62, 0x0a))
TRUE
"txt"
"txt"
TRUE
TRUE
"first"
"invalid connection"
"next"
c("first", "\"first\"")
"#,
    )
    .expect("run capture probe");
}

#[test]
fn capture_file_results_are_invisible() {
    check(
        r#"f<-tempfile()
dput(withVisible(capture.output(123,file=f)))
dput(withVisible(capture.output(123)))
dput(withVisible(capture.output(message("Hi"),type="message",file=f)))
dput(withVisible(capture.output(message("Hi"),type="message")))
dput(withVisible(sink(f)))
sink()
dput(readLines(f))
unlink(f)
"#,
        r#"list(value = NULL, visible = FALSE)
list(value = "[1] 123", visible = TRUE)
list(value = NULL, visible = FALSE)
list(value = "Hi", visible = TRUE)
"list(value = NULL, visible = FALSE)"
"#,
    )
    .expect("run capture probe");
}

#[test]
fn capture_orders_pending_output_with_connection_reads_and_writes() {
    check(
        r#"con<-textConnection("a","w")
capture.output({cat("1\n");d <- textConnectionValue(con);writeLines("2",con);cat("3\n")},file=con)
dput(d);close(con);dput(a)
con<-rawConnection(raw(),"wb")
capture.output({cat("1\n");d <- rawConnectionValue(con);writeLines("2",con);cat("3\n")},file=con)
dput(d);dput(rawToChar(rawConnectionValue(con)));close(con)
p<-tempfile()
con<-file(p,"w")
capture.output({cat("1\n");writeLines("2",con);cat("3\n")},file=con)
close(con);dput(readLines(p))
con<-file(p,"w")
capture.output({message("1");writeLines("2",con);message("3")},type="message",file=con)
close(con);dput(readLines(p));unlink(p)
"#,
        r#""1"
c("1", "2", "3")
as.raw(c(0x31, 0x0a))
"1\n2\n3\n"
c("1", "2", "3")
c("1", "2", "3")
"#,
    )
    .expect("run capture probe");
}
