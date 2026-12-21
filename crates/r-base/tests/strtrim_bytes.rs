#![forbid(unsafe_code)]

use r_base::session::Session;
use r_core::locale::NativeEncoding;

#[test]
fn str_and_strtrim_preserve_native_bytes_and_translate_marks() {
    for (native, expected) in [
        (
            NativeEncoding::Ascii,
            r#" chr "\304\210\251\002"
 chr "<U+0108><a9>\002"
 chr "<c4><88><a9>\002"
 chr "\\xc4\\x88\\xa9\\x02"
"#,
        ),
        (
            NativeEncoding::Utf8,
            r#" chr "Ĉ\xa9\002"
 chr "Ĉ\xa9\002"
 chr "Äˆ©\002"
 chr "\\xc4\\x88\\xa9\\x02"
"#,
        ),
    ] {
        let mut session = Session::try_new().expect("initialize session");
        session.heap.io.native_encoding = native;
        let got = session
            .eval_script(
                r#"
for(enc in c("unknown","UTF-8","latin1","bytes")) {
    x <- rawToChar(as.raw(c(0xc4,0x88,0xa9,2)))
    Encoding(x)<-enc
    str(x)
}
"#,
            )
            .unwrap();
        assert_eq!(got, expected);
    }
}

#[test]
fn strtrim_stops_at_the_first_unit_that_exceeds_the_column_budget() {
    let mut session = Session::try_new().expect("initialize session");
    session.heap.io.native_encoding = NativeEncoding::Utf8;
    session.eval_script(r#"
x <- rawToChar(as.raw(c(65,255,66)))
stopifnot(identical(strtrim(x,0L),""),
          identical(tryCatch(strtrim(x,1L),error=conditionMessage),"invalid multibyte string at '<ff>B'"),
          identical(strtrim(character(),-1L),character()),
          identical(strtrim(rep("abc",4),1:2),c("a","ab","a","ab")),
          identical(strtrim("abc",c(2L,1L)),"ab"),
          identical(strtrim(structure("ab",note="ok"),1L),structure("a",note="ok")))
"#).unwrap();
}

#[cfg(target_os = "macos")]
#[test]
fn apple_native_translation_preserves_the_prefix_at_cp1252_errors() {
    let mut session = Session::try_new().expect("initialize session");
    session.heap.io.native_encoding = NativeEncoding::Ascii;
    session
        .eval_script(
            r#"
native <- function(bytes) {
    x <- rawToChar(as.raw(bytes))
    Encoding(x) <- "latin1"
    strtrim(x, 200L)
}
for (bad in c(0x81,0x8d,0x8f,0x90,0x9d)) {
    escaped <- sprintf("<%02x>",bad)
    stopifnot(identical(native(c(0xcc,bad,65)),paste0("?",escaped,"A")),
              identical(native(c(0xcc,65,0x80,bad,0xe9)),paste0("?A?",escaped,"<e9>")),
              identical(native(c(0x85,bad)),paste0("& ",escaped)),
              identical(native(c(0xe9,rep(65,30L),bad)),paste0("?",strrep("A",30L),escaped)),
              identical(native(c(0xe9,rep(65,31L),bad)),paste0("<e9>",strrep("A",31L),escaped)))
}
"#,
        )
        .unwrap();
}
