## The browser cannot hold the expanded base manual in its bounded heap.
## Each record is a complete GNU serialization stream. Decoding one topic
## therefore also reconstructs its private source reference environment.
`[[.Rd_archive` <- function(x, ...) {
    doc <- unclass(x)[[...]]
    if(is.raw(doc)) unserialize(doc) else doc
}
`$.Rd_archive` <- function(x, name) x[[name, exact = FALSE]]
`[.Rd_archive` <- function(x, ...) structure(unclass(x)[...], class = "Rd_archive")
as.list.Rd_archive <- function(x, ...)
    lapply(unclass(x), function(doc) if(is.raw(doc)) unserialize(doc) else doc)
print.Rd_archive <- function(x, ...) {
    print(names(x), ...)
    invisible(x)
}
