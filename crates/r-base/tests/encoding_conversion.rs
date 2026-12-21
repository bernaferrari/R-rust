#![forbid(unsafe_code)]

use r_base::session::Session;
use r_core::locale::NativeEncoding;

#[test]
fn conversion_honors_marks_attributes_and_native_locale() {
    let mut session = Session::try_new().expect("initialize session");
    session.heap.io.native_encoding = NativeEncoding::Ascii;
    session
        .eval_script(
            r#"
x <- rawToChar(as.raw(c(195,167)))
u <- x
Encoding(u) <- "UTF-8"
l <- rawToChar(as.raw(231))
Encoding(l) <- "latin1"
b <- x
Encoding(b) <- "bytes"
stopifnot(identical(enc2native(x),x),
          identical(enc2utf8(x),"<c3><a7>"),
          identical(enc2native(u),"<U+00E7>"),
          identical(enc2utf8(l),u),
          identical(enc2native(b),b), identical(enc2utf8(b),b),
          identical(tryCatch(enc2utf8(1L),error=conditionMessage),
                    "argument is not a character vector"))
"#,
        )
        .unwrap();
    session.heap.io.native_encoding = NativeEncoding::Utf8;
    session
        .eval_script(
            r#"
a <- structure(c(x,l,b,NA_character_), names=letters[1:4], extra=3L)
for (z in list(enc2native(a), enc2utf8(a))) {
 stopifnot(identical(attributes(z),attributes(a)),is.na(z[4]),
           identical(unname(Encoding(z)),c("UTF-8","UTF-8","bytes","unknown")),
           identical(charToRaw(z[1]),charToRaw(z[2])))
}
stopifnot(identical(Encoding(l),"latin1"), identical(Encoding(x),"unknown"))
"#,
        )
        .unwrap();
}
