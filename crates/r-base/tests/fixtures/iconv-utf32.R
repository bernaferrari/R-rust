local({
    wire <- list(as.raw(c(0,0,0x11,0)), as.raw(c(0,0,0x20,0)),
                 as.raw(c(0,0,0,4)), as.raw(c(0xff,0xff,0xff,0x7f)),
                 as.raw(c(65,0,0,0x80)), as.raw(c(0,0xd8,0,0x80)))
    utf16 <- c(rep(list(as.raw(c(63,0))),4L),
               list(as.raw(c(65,0)),as.raw(c(0,0xd8))))
    utf8 <- list(as.raw(c(0xf4,0x90,0x80,0x80)), as.raw(c(0xf8,0x88,0x80,0x80,0x80)),
                 as.raw(c(0xfc,0x84,0x80,0x80,0x80,0x80)),
                 as.raw(c(0xfd,0xbf,0xbf,0xbf,0xbf,0xbf)), as.raw(63), as.raw(63))
    for (from in c("UTF-32LE","UTF-32BE")) {
        src <- if (from=="UTF-32LE") wire else lapply(wire,rev)
        for (sub in c(NA_character_,"","?","byte")) {
            convert <- function(to) iconv(src,from,to,sub,toRaw=TRUE)
            stopifnot(identical(convert("UTF-16LE"),utf16),
                      identical(convert("UTF-16BE"),lapply(utf16,rev)),
                      identical(convert("UTF-32LE"),wire),
                      identical(convert("UTF-32BE"),lapply(wire,rev)),
                      identical(convert("UTF-8"),utf8))
        }
    }
    invisible(NULL)
})
