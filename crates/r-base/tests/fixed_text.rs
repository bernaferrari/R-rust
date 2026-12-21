#![forbid(unsafe_code)]
use r_base::session::Session;
use r_core::locale::NativeEncoding;

fn session() -> Result<Session, r_base::session::BootstrapError> {
    let mut session = Session::try_new()?;
    session.heap.io.native_encoding = NativeEncoding::Utf8;
    r_core::vfile::enable_browser_files(&mut session.heap);
    Ok(session)
}

#[test]
fn fixed_width_records_and_visibility() {
    session()
        .expect("initialize session")
        .eval_script(
            r#"
err <- function(expr) tryCatch(expr,error=conditionMessage)
stopifnot(identical(writeChar("x",raw()),as.raw(c(120,0))),
          identical(writeChar(c("x","yz"),raw(),1),as.raw(c(120,0))),
          identical(writeChar(c("x","yz"),raw(),eos=";"),as.raw(c(120,59,0,121,122,59,0))),
          identical(writeChar(c("","yz"),raw(),c(0,1),eos=NULL),charToRaw("y")),
          identical(suppressWarnings(writeChar("a",raw(),4,eos=NULL)),as.raw(c(97,0,0,0))),
          identical(err(writeChar("x",raw(),-1L)),"invalid 'nchars' argument"),
          identical(err(writeChar("x",raw(),c(1,2))),"'object' is too short"),
          identical(err(writeChar(1L,raw())),"can only write character objects"),
          identical(err(writeChar("x",raw(),eos=1L)),"invalid 'sep' argument"),
          identical(err(writeChar("x",raw(),useBytes=NA)),"invalid 'useBytes' argument"),
          identical(writeChar("x",raw(),nchars=integer()),raw()),
          withVisible(writeChar("x",raw()))$visible)
stopifnot(identical(readChar(charToRaw("x"),c(0,1,0,1)),c("","x","")),
          identical(readChar(charToRaw("ABC"),c(1,5,2)),c("A","BC")),
          identical(readChar(raw(),1),character()),
          identical(err(readChar(as.raw(1:2),NA)),"invalid 'nchars' argument"))
con <- rawConnection(raw(),"wb")
stopifnot(!withVisible(writeChar("x",con))$visible,
          identical(rawConnectionValue(con),as.raw(c(120,0))))
close(con)
p <- tempfile()
stopifnot(!withVisible(writeChar("abc",p,eos=NULL))$visible,
          identical(readChar(p,c(1,2)),c("a","bc")))
invisible(unlink(p))
"#,
        )
        .unwrap();
}

#[test]
fn multibyte_padding_and_byte_count_follow_gnu_pr19112() {
    session().expect("initialize session").eval_script(r#"
s <- strrep("é",100L)
d <- strrep("😀",100L)
stopifnot(nchar(s)==100L,nchar(d)==100L,nchar(d,"bytes")==400L)
for (x in list(s,d)) {
    n <- nchar(x,"bytes")
    p <- tempfile()
    f <- file(p,"wb")
    suppressWarnings(writeChar(x,f,n-1L,eos=NULL))
    close(f)
    r <- suppressWarnings(writeChar(x,raw(),n-1L,eos=NULL))
    stopifnot(length(r)==2*n-101L,identical(r,c(charToRaw(x),raw(n-101L))),
              file.size(p)==length(r),identical(readChar(p,100L),x),
              identical(suppressWarnings(readChar(p,n)),x),
              identical(readChar(charToRaw(x),c(1L,99L)),c(substr(x,1,1),substr(x,2,100))),
              identical(writeChar(x,raw(),1L,NULL),charToRaw(substr(x,1,1))))
    invisible(unlink(p))
}
stopifnot(identical(tryCatch(readChar(as.raw(195),1),error=conditionMessage),"invalid UTF-8 input in readChar()"))
"#).unwrap();
}

#[test]
fn fixed_width_padding_obeys_memory_limits_before_allocation() {
    let mut session = session().expect("initialize session");
    session.heap.limits.memory_cap_bytes = Some(session.heap.payload_bytes() + 120000);
    let err = session
        .eval_script("writeChar('x', raw(), 1000000L)")
        .unwrap_err();
    assert!(err.to_string().contains("memory limit exceeded"));
    assert!(!session.heap.limits.memory_cap_tripped);
    assert_eq!(session.eval_script("1L").unwrap(), "[1] 1\n");
}

#[test]
fn readchar_text_warning_precedes_input_and_survives_reentry() {
    let output = session().expect("initialize session").eval_script(r#"
p <- tempfile()
cat("Hello World",file=p)
con <- file(p, "r")
zz <- readChar(con,100)
stopifnot(identical(zz,"Hello World"))
close(con)
con <- file(p, "rt")
seen <- list()
read1 <- function() withCallingHandlers(readChar(con, 2L, useBytes=TRUE), warning=function(w) {
    invisible(gc())
    seen[[length(seen)+1L]] <<- list(conditionMessage(w),conditionCall(w))
    invokeRestart("muffleWarning")
})
escape <- tryCatch(withCallingHandlers(readChar(con, 1L), warning=function(w) stop("escaped")), error=conditionMessage)
stopifnot(identical(escape,"escaped"), identical(read1(),"He"), identical(read1(),"ll"),
          length(seen)==2L, identical(seen[[1L]],seen[[2L]]),
          identical(seen[[1L]],list("text connection used with readChar(), results may be incorrect",
                                    quote(readChar(con, 2L, useBytes = TRUE)))))
close(con)
options(warn=2)
for (con in list(file(p,"rb"), file(p), rawConnection(charToRaw("Hello")))) {
    stopifnot(identical(readChar(con,2L),"He"))
    close(con)
}
err <- function(x) tryCatch(x,error=conditionMessage)
con <- textConnection("xyz")
stopifnot(identical(readChar(con,integer()), character()), identical(err(readChar(con,1,useBytes=NA)),"invalid 'useBytes' argument"),
    identical(suppressWarnings(err(readChar(con,2L))),"'read' not enabled for this connection"),
    identical(suppressWarnings(err(readChar(con,0L,useBytes=TRUE))),"'read' not enabled for this connection"),
    identical(suppressWarnings(readChar(con,0L)),""))
close(con)
stopifnot(identical(err(readChar(con,integer())),"invalid connection"))
con <- file(p,"w")
stopifnot(identical(err(readChar(con,integer())),"cannot read from this connection"))
close(con)
unlink(p)
cat("ok\n")
"#).unwrap();
    assert_eq!(
        output,
        "Warning message:\nIn readChar(con, 100) :\n  text connection used with readChar(), results may be incorrect\nok\n"
    );
}
