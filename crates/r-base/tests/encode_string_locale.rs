#![forbid(unsafe_code)]

use r_base::session::Session;
use r_core::locale::NativeEncoding;

#[test]
fn encode_string_preserves_marked_utf8_and_measures_before_padding() {
    for native in [NativeEncoding::Ascii, NativeEncoding::Utf8] {
        let mut session = Session::try_new().expect("initialize session");
        session.heap.io.native_encoding = native;
        let glibc =
            cfg!(all(target_os = "linux", target_env = "gnu")) && native == NativeEncoding::Ascii;
        session
            .eval_script(if glibc {
                "is_glibc_ascii <- TRUE"
            } else {
                "is_glibc_ascii <- FALSE"
            })
            .unwrap();
        session.eval_script(r#"
mk <- function(bytes, enc) {
    s <- rawToChar(as.raw(bytes))
    Encoding(s) <- enc
    s
}
utf <- mk(c(0xc4,0x88,0xa9,2),"UTF-8")
unknown <- mk(c(0xc4,0x88,0xa9,2),"unknown")
latin <- mk(233,"latin1")
bytes <- mk(233,"bytes")
quoted <- function(x) encodeString(x,quote='"')
expected <- if (is_glibc_ascii) '"\\u0108\\xa9\\002"' else paste0('"',intToUtf8(264L),'\\xa9\\002"')
stopifnot(identical(charToRaw(quoted(utf)),charToRaw(expected)),
          identical(Encoding(quoted(utf)),if (is_glibc_ascii) "unknown" else "UTF-8"),
          identical(Encoding(quoted(unknown)),"unknown"),
          identical(Encoding(quoted(latin)),"unknown"),
          identical(encodeString(c("x",NA_character_),NA,quote="'",justify="right"),c(" 'x'","  NA")),
          identical(encodeString(c("x",NA_character_),NA,justify="right"),c(" x","<NA>")),
          identical(encodeString(c("x",NA_character_),NA,na.encode=FALSE),c("x",NA_character_)),
          identical(encodeString(c(bytes,"Z"),NA,quote='"',justify="right"),c('"\\\\xe9"','   "Z"')))
"#).unwrap();
    }
}
