#![forbid(unsafe_code)]
use r_base::session::Session;
use r_core::locale::NativeEncoding;

#[test]
fn native_cat_bytes_keep_channel_order_and_separators() {
    let mut session = Session::try_new().expect("initialize session");
    session.heap.io.native_encoding = NativeEncoding::Ascii;
    let src = r#"v <- rawToChar(as.raw(255))
cat("A","B",sep=v)
cat(v,file=stderr())
cat(v)
Encoding(v) <- "bytes"
cat(v)
"#;
    let result = session.eval_full(src);
    assert_eq!(result.error, None);
    assert_eq!(result.stdout_bytes, b"A\xffB\xff\\xff");
    assert_eq!(result.output_bytes, b"A\xffB\xff\xff\\xff");
    assert_eq!(result.stderr, "\u{fffd}");
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert!(session.eval_to_streams(src, &mut out, &mut err).unwrap());
    assert_eq!(out, result.stdout_bytes);
    assert_eq!(err, b"\xff");
}

#[test]
fn native_bytes_charge_the_console_cap_once_across_both_channels() {
    let mut session = Session::try_new().expect("initialize session");
    session.heap.io.output_byte_cap = Some(3);
    let result = session
        .eval_full("v <- rawToChar(as.raw(255)); cat(v); cat(v,file=stderr()); cat(v,v,sep='')");
    assert_eq!(result.error, None);
    assert_eq!(
        result.output_bytes,
        b"\xff\xff\xff\n[captured console output truncated by runtime limit]"
    );
    assert_eq!(session.heap.io.output_bytes_emitted, 3);
}

#[test]
fn cat_fill_coerces_numeric_width_before_enabling_labels() {
    let mut session = Session::try_new().expect("initialize session");
    let result = session.eval_full(
        r#"
suppressWarnings(cat(c("a","b"),fill=0.75,labels="L"))
cat("|")
suppressWarnings(cat(c("a","b"),fill=2147483648,labels="L"))
cat("|")
cat(c("a","b"),fill=3.75,labels="L")
"#,
    );
    assert_eq!(result.error, None);
    assert_eq!(result.stdout_bytes, b"a b|a b|L a \nL b\n");
}

#[test]
fn cat_fill_uses_item_bytes_and_separator_columns() {
    let mut session = Session::try_new().expect("initialize session");
    session.heap.io.native_encoding = NativeEncoding::Utf8;
    let result = session.eval_full(
        r#"
cat(c("é","a","你"),fill=4)
cat(c("x","y","z"),sep="\t",fill=5)
cat(c("a","b","c"),sep="你",fill=6)
"#,
    );
    assert_eq!(result.error, None);
    assert_eq!(
        result.stdout_bytes,
        "é \na \n你\nx\t\ny\t\nz\na你b你\nc\n".as_bytes()
    );
}

#[test]
fn cat_fill_encodes_wrapped_labels_and_pads_empty_fields() {
    for (native, escaped) in [
        (NativeEncoding::Ascii, r"\377"),
        (NativeEncoding::Utf8, r"\xff"),
    ] {
        let mut session = Session::try_new().expect("initialize session");
        session.heap.io.native_encoding = native;
        let result = session.eval_full(
            r#"
cat(c("a","b","c"),labels=c("k\t",""),fill=4)
cat(c("x","Y"),labels="\t",fill=6)
cat(c("x","Y"),labels="\t",fill=7)
v <- rawToChar(as.raw(255))
cat(c(v,"A"),fill=5,labels=v)
Encoding(v) <- "bytes"
cat(c("a","b","c"),labels=v,fill=9)
"#,
        );
        assert_eq!(result.error, None);
        let mut expected = b"k\t a \n  b \nk\\t c\n\t x \n\\t Y\n\t x Y\n\xff \xff \n".to_vec();
        expected.extend_from_slice(escaped.as_bytes());
        expected.extend_from_slice(b" A\n\\xff a b \n\\\\xff c\n");
        assert_eq!(result.stdout_bytes, expected);
    }
}
