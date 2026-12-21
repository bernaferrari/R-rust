#![forbid(unsafe_code)]

use r_base::session::Session;
use r_core::locale::NativeEncoding;

#[test]
fn read_lines_removes_only_the_first_utf8_signature_per_call() {
    let mut session = Session::try_new().expect("initialize session");
    session.heap.io.native_encoding = NativeEncoding::Utf8;
    session
        .eval_script(
            r#"
        b <- "\ufeff"
        z <- paste0(b,c("café","東京","🏠"))
        f <- textConnection(z)
        stopifnot(identical(readLines(f,1L),"café"),
                  identical(readLines(f), c("東京",z[3])))
        close(f)
        f <- textConnection(c(paste0(b,b,"A"),"B"))
        stopifnot(identical(readLines(f), c(paste0(b,"A"), "B")))
        close(f)
        bytes <- as.raw(c(0,239,187,191,65,0,66,10,67,0,68,10,69,0,70))
        f <- rawConnection(bytes)
        w <- character()
        ans <- withCallingHandlers(readLines(f),warning=function(cnd) {
            w <<- c(w, conditionMessage(cnd))
            invokeRestart("muffleWarning")
        })
        close(f)
        stopifnot(identical(ans,c("","C","E")),
                  identical(w,c(paste("line",1:3,"appears to contain an embedded nul"),
                                "incomplete final line found on 'bytes'")))
        f <- rawConnection(bytes)
        stopifnot(identical(readLines(f,skipNul=TRUE,warn=FALSE), c("AB","CD","EF")))
        close(f)
    "#,
        )
        .expect("readLines UTF-8 and nul handling");
}
