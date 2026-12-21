#![forbid(unsafe_code)]
use r_base::session::Session;
use r_core::locale::NativeEncoding;

#[test]
fn stop_translates_marked_data_and_returns_native_condition_bytes() {
    let mut session = Session::try_new().expect("initialize session");
    session.heap.io.native_encoding = NativeEncoding::Ascii;
    session
        .eval_script(
            r#"
        native <- rawToChar(as.raw(c(206,177)))
        marked <- native
        Encoding(marked) <- "UTF-8"
        for (msg in list(native, marked)) {
            expected <- if (Encoding(msg)=="unknown") native else "<U+03B1>"
            first <- tryCatch(stop(msg, domain=NA), error=conditionMessage)
            second <- tryCatch(stop(msg), error=conditionMessage)
            stopifnot(identical(Encoding(first),"unknown"), identical(Encoding(second),"unknown"),
                      identical(charToRaw(first), charToRaw(expected)), identical(first, second))
        }
        mixed <- tryCatch(stop(native, marked, domain=NA), error=conditionMessage)
        stopifnot(identical(mixed, "<ce><b1><U+03B1>"))
        stopifnot(identical(Encoding(conditionMessage(simpleError(marked))), "UTF-8"))
    "#,
        )
        .unwrap();
    session.heap.io.native_encoding = NativeEncoding::Utf8;
    session.eval_script(r#"
        text <- tryCatch(stop(marked), error=conditionMessage)
        stopifnot(identical(Encoding(text),"unknown"), identical(charToRaw(text), charToRaw(native)))
    "#).unwrap();
}
