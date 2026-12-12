# GNU's iconv wrapper exactly — the internal conversion lattice answering
# the portable codecs the byte contracts arrange.
iconv <- function(x, from = "", to = "", sub = NA, mark = TRUE, toRaw = FALSE)
{
    if (!(is.character(x) || (is.list(x) && is.null(oldClass(x)))))
        x <- as.character(x)
    .Internal(iconv(x, from, to, as.character(sub), mark, toRaw))
}
iconvlist <- function() sort.int(.Internal(iconv(NULL, "", "", "", TRUE, FALSE)))
