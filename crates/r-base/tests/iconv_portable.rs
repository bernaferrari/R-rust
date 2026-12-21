#![forbid(unsafe_code)]

use r_base::session::Session;
use r_core::locale::NativeEncoding;

#[test]
fn iconv_honors_each_source_mark_and_preserves_failed_raw_entries() {
    for native in [NativeEncoding::Utf8, NativeEncoding::Ascii] {
        let mut session = Session::try_new().expect("initialize session");
        session.heap.io.native_encoding = native;
        session
            .eval_script(
                r#"
latin <- rawToChar(as.raw(233L))
Encoding(latin) <- "latin1"
utf <- intToUtf8(233L)
for (x in list(c(latin,utf), c(utf,latin))) {
    stopifnot(identical(iconv(x,to="UTF-8",toRaw=TRUE),rep(list(charToRaw(utf)),2L)),
              identical(iconv(x,to="latin1",toRaw=TRUE),rep(list(charToRaw(latin)),2L)))
}
invalid <- list(as.raw(c(65L,255L,66L)), NULL)
stopifnot(identical(iconv(invalid,"UTF-8","UTF-16LE",toRaw=TRUE),invalid),
          identical(iconv(invalid,"UTF-8","UTF-16LE"),c(NA_character_,NA_character_)),
          identical(iconvlist(),sort(iconvlist())))
if (!l10n_info()[["MBCS"]]) {
    stopifnot(identical(iconv(c(latin,utf),to="",toRaw=TRUE), list(NULL,NULL)),
              identical(iconv(c(latin,utf),to="",sub="byte"), c("<e9>","<c3><a9>")))
}
"#,
            )
            .unwrap();
    }
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[test]
fn glibc_c_locale_uses_the_portable_latin1_transliteration_subset() {
    let mut session = Session::try_new().expect("initialize session");
    session.heap.io.native_encoding = NativeEncoding::Ascii;
    session
        .eval_script(
            r#"
        x <- c("Ekstr\xf8m", "J\xf6reskog", "bi\xdfchen Z\xfcrcher")
        stopifnot(identical(iconv(x, "latin1", "ASCII//TRANSLIT"),
                            c("Ekstr?m", "J?reskog", "bisschen Z?rcher")))
    "#,
        )
        .unwrap();
}

#[test]
fn portable_iconv_rejects_unavailable_codecs_in_both_directions() {
    Session::try_new().expect("initialize session").eval_script(r#"
        unsupported <- c("SHIFT_JIS", "GB18030", "ISO-2022-JP", "ISO-8859-12")
        stopifnot(!any(unsupported %in% iconvlist()))
        for (name in unsupported) {
            encode <- tryCatch(iconv("a", "UTF-8", name), error = conditionMessage)
            decode <- tryCatch(iconv("a", name, "UTF-8"), error = conditionMessage)
            stopifnot(identical(encode, sprintf("unsupported conversion from 'UTF-8' to '%s'", name)),
                      identical(decode, sprintf("unsupported conversion from '%s' to 'UTF-8'", name)))
        }
    "#).unwrap();
}
