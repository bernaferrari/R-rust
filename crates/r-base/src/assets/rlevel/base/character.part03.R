## GNU's length arrangement exactly — substring answers the longest
## argument's length with text recycled, where substr answers length(x).
substring <- function(text, first, last = 1000000L) {
    n <- max(length(text), length(first), length(last))
    if (length(text) < n && length(text) > 0) {
        text <- rep_len(text, n)
    }
    substr(text, first, last)
}


