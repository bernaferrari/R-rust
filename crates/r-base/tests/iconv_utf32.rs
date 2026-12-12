#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn scalar_surrogate_and_partial_utf32_units() {
    Session::new().eval_script(r#"
for (from in c("UTF-32LE","UTF-32BE")) {
    wire <- list(as.raw(c(65,0,0,0)), as.raw(c(0xff,0xff,0x10,0)),
                 as.raw(c(0,0xd8,0,0)), as.raw(c(0x41,0,0)))
    if (from=="UTF-32BE") wire <- lapply(wire,rev)
    for (to in c("UTF-16LE","UTF-16BE")) {
        expected <- list(as.raw(c(65,0)),as.raw(c(0xff,0xdb,0xff,0xdf)))
        if (to=="UTF-16BE") expected <- list(as.raw(c(0,65)),as.raw(c(0xdb,0xff,0xdf,0xff)))
        out <- iconv(wire,from,to,sub="byte",toRaw=TRUE)
        escapes <- lapply(wire[3:4],function(x) charToRaw(paste0("<", as.character(x), ">",collapse="")))
        stopifnot(identical(out,c(expected,escapes)),
                  identical(iconv(wire,from,to,toRaw=TRUE),c(expected,wire[3:4])))
    }
}
"#).unwrap();
}

#[cfg(any(target_os = "macos", target_arch = "wasm32"))]
#[test]
fn extended_utf32_wire_values() {
    Session::new()
        .eval_script(include_str!("fixtures/iconv-utf32.R"))
        .unwrap();
}
