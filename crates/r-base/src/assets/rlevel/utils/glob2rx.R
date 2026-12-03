glob2rx <- function(pattern, trim.head = FALSE, trim.tail = TRUE) {
    ## GNU's arrangement exactly — the gsub chain translating wildcards
    ## byte-exact as utils arranges.
    if (!length(pattern)) return(character())
    p <- gsub(".", "\\.", paste0("^", pattern, "$"), fixed = TRUE)
    p <- gsub("?", ".", gsub("*", ".*", p, fixed = TRUE), fixed = TRUE)
    p <- gsub("([^\\])\\(", "\\1\\\\(", p)
    p <- gsub("([^\\])\\[", "\\1\\\\[", p)
    p <- gsub("([^\\])\\{", "\\1\\\\{", p)
    if (trim.tail)
        p <- sub(".*$", "", p, fixed = TRUE)
    if (trim.head)
        p <- sub("^.*", "", p, fixed = TRUE)
    p
}

