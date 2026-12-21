use r_core::locale::NativeEncoding;

#[test]
fn renctest_translates_latin1_through_ascii_native_copyback() {
    let mut session = crate::session::Session::try_new().expect("initialize session");
    session.heap.io.native_encoding = NativeEncoding::Ascii;
    let full = session.eval_full(
        r#"require("tools", quietly = TRUE)
x <- "a\xE7\xFAcar"
Encoding(x) <- "latin1"
y <- .C(tools:::C_Renctest, x)[[1]]
cat(paste(as.character(charToRaw(y)), collapse = " "), Encoding(y), identical(x, y), "\n")
"#,
    );
    assert!(full.error.is_none(), "error: {:?}", full.error);
    assert_eq!(
        full.stdout_bytes,
        b"'a<e7><fa>car', nbytes = 12\n61 3c 65 37 3e 3c 66 61 3e 63 61 72 unknown FALSE \n"
    );
}

#[test]
fn renctest_preserves_unmarked_native_bytes_byte_exactly() {
    let mut session = crate::session::Session::try_new().expect("initialize session");
    session.heap.io.native_encoding = NativeEncoding::Ascii;
    let full = session.eval_full(
        r#"require("tools", quietly = TRUE)
x <- "a\xE7\xFAcar"
y <- .C(tools:::C_Renctest, x)[[1]]
cat(paste(as.character(charToRaw(y)), collapse = " "), Encoding(y), identical(x, y), "\n")
"#,
    );
    assert!(full.error.is_none(), "error: {:?}", full.error);
    let expected = b"'a\xe7\xfacar', nbytes = 6\n61 e7 fa 63 61 72 unknown TRUE \n";
    assert_eq!(full.stdout_bytes, expected);
    // quietly=TRUE suppresses the package startup message.
    assert_eq!(full.output_bytes, expected);
}

#[test]
fn renctest_utf8_native_copyback_is_encoding_neutral() {
    let mut session = crate::session::Session::try_new().expect("initialize session");
    session.heap.io.native_encoding = NativeEncoding::Utf8;
    let full = session.eval_full(
        r#"require("tools", quietly = TRUE)
x <- "a\xE7\xFAcar"
Encoding(x) <- "latin1"
y <- .C(tools:::C_Renctest, x)[[1]]
cat(paste(as.character(charToRaw(y)), collapse = " "), Encoding(y), identical(x, y), "\n")
"#,
    );
    assert!(full.error.is_none(), "error: {:?}", full.error);
    assert_eq!(
        full.stdout_bytes,
        "'açúcar', nbytes = 8\n61 c3 a7 c3 ba 63 61 72 unknown TRUE \n".as_bytes()
    );
}
