## GNU's concatenation methods exactly — classed inputs concatenating
## with the class preserved exactly as the arrangements arrange.
## GNU's c.Date exactly — inputs converting through as.Date before the
## day concatenation exactly as the method arranges.
c.Date <- function(..., recursive = FALSE) {
    vals <- unlist(lapply(list(...), function(e) unclass(as.Date(e))))
    structure(vals, class = "Date")
}
