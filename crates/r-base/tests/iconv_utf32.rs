#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn scalar_surrogate_and_partial_utf32_units() {
    Session::try_new().expect("initialize session").eval_script(r#"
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
    Session::try_new()
        .expect("initialize session")
        .eval_script(include_str!("fixtures/iconv-utf32.R"))
        .unwrap();
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[test]
fn glibc_utf32_rejects_non_scalars_before_encoding() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
for (from in c("UTF-32LE", "UTF-32BE")) {
    unit <- function(x) if (from == "UTF-32LE") as.raw(x) else rev(as.raw(x))
    a <- unit(c(65,0,0,0))
    bad <- list(unit(c(0,0xd8,0,0)), unit(c(0,0,0x11,0)), unit(c(255,255,31,0)),
                unit(c(65,0,0,128)))
    tailBytes <- as.raw(c(0xaa,0xbb,0xcc))
    wire <- c(bad, list(c(a,bad[[2L]],unit(c(0,0,1,0))), c(a,tailBytes)))
    for (to in c("UTF-8", "UTF-16LE", "UTF-16BE", "UTF-32LE", "UTF-32BE")) {
        good <- iconv(c("A",intToUtf8(65536L)), "UTF-8", to, toRaw=TRUE)
        stopifnot(identical(iconv(wire, from, to, toRaw=TRUE), wire))
        for (sub in c("", "?", "byte")) {
            replaceBytes <- function(x) {
                text <- if (sub == "byte") paste0("<",as.character(x),">",collapse="")
                        else strrep(sub,length(x))
                charToRaw(text)
            }
            expected <- c(lapply(bad, replaceBytes),
                          list(c(good[[1L]], replaceBytes(bad[[2L]]), good[[2L]]),
                               c(good[[1L]], replaceBytes(tailBytes))))
            stopifnot(identical(iconv(wire, from, to, sub=sub, toRaw=TRUE), expected))
        }
    }
}
"#,
        )
        .unwrap();
}
