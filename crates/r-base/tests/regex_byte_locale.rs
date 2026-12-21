#![forbid(unsafe_code)]
use r_base::session::Session;
use r_core::locale::NativeEncoding;

#[test]
fn byte_subjects_use_session_class_tables_without_changing_unicode_mode() {
    for encoding in [NativeEncoding::Ascii, NativeEncoding::Utf8] {
        let mut session = Session::try_new().expect("initialize session");
        session.heap.io.native_encoding = encoding;
        let darwin = cfg!(target_os = "macos") && encoding == NativeEncoding::Utf8;
        session
            .eval_script(if darwin {
                "darwin <- TRUE"
            } else {
                "darwin <- FALSE"
            })
            .unwrap();
        session.eval_script(r#"
        v <- vapply(c(0x41,0x61,0xaa,0xb5,0xc3,0xf0,0xa9,0xff,0xa0,0xad), function(i)rawToChar(as.raw(i)),character(1))
        Encoding(v) <- "bytes"
        alpha <- if (darwin) c(1L,2L,3L,4L,5L,6L,8L) else 1:2
        upper <- if (darwin) c(1L,5L) else 1L
        lower <- if (darwin) c(2L,4L,6L,8L) else 2L
        stopifnot(identical(grep("[[:alpha:]]",v,perl=TRUE),alpha),
                  identical(grep("[[:word:]]",v,perl=TRUE),alpha),
                  identical(grep("[[:^alpha:]]",v,perl=TRUE),setdiff(1:10,alpha)),
                  identical(grep("\\w",v,perl=TRUE),alpha),
                  identical(grep("\\b.",v,perl=TRUE),alpha),
                  identical(grep("[[:upper:]]",v,perl=TRUE,ignore.case=TRUE),alpha),
                  identical(which(regexpr("[[:upper:]]",v,perl=TRUE,useBytes=TRUE) > 0L),upper),
                  identical(grep("[[:lower:]]",v,perl=TRUE,useBytes=TRUE),lower),
                  identical(grep("(*UCP)\\w",v,perl=TRUE),c(1L,2L,3L,4L,5L,6L,8L)))
        m <- gregexpr("[[:alpha:]]", intToUtf8(233),perl=TRUE,useBytes=TRUE)[[1L]]
        stopifnot(identical(as.integer(m),if (darwin) 1L else -1L),
                  identical(attr(m,"index.type"),"bytes"),
                  regexpr("[[:alpha:]]", intToUtf8(233),perl=TRUE) == -1L)
        stopifnot(identical(gsub("[[:alpha:]]", "!", v[5L], perl=TRUE),
                            if (darwin) "!" else v[5L]))
        "#).unwrap();
    }
}
