#![forbid(unsafe_code)]

use r_base::session::Session;
use r_core::locale::NativeEncoding;

#[test]
fn diagnostic_tail_uses_the_session_encoding() {
    for (encoding, expected) in [
        (NativeEncoding::Ascii, "c3 61 ff"),
        (NativeEncoding::Latin1, "c3 61 ff"),
        (NativeEncoding::Utf8, "61 61"),
    ] {
        let mut session = Session::try_new().expect("initialize session");
        session.heap.io.native_encoding = encoding;
        let result = session.eval_full(
            r#"
            options(warning.length=100L)
            x <- rawToChar(as.raw(c(rep(97,83),195,169,255)))
            Encoding(x) <- "UTF-8"
            m <- tryCatch(toupper(x), error=conditionMessage)
            invisible(gc())
            .Internal(seterrmessage(rawToChar(as.raw(c(97,255)))))
            b <- charToRaw(m); cat(as.character(c(b[length(b)], charToRaw(geterrmessage()))))
            "#,
        );
        assert_eq!(result.error, None, "{encoding:?}");
        assert_eq!(result.stdout_bytes, expected.as_bytes(), "{encoding:?}");
    }
}
