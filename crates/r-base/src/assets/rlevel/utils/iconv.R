# GNU's localeToCharset exactly as the locale-name mapping arranges: the
# C/POSIX lattice answers ASCII, UTF-8 locales answer the UTF-8 charset.
localeToCharset <- function(locale = Sys.getlocale()) {
    vapply(locale, function(loc) {
        if (loc %in% c("C", "POSIX")) {
            "ASCII"
        } else if (grepl("UTF-8|utf8|UTF8", loc, ignore.case = TRUE)) {
            "UTF-8"
        } else {
            "ASCII"
        }
    }, character(1))
}

