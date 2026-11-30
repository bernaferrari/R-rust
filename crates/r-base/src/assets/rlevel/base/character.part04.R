# GNU's strrep exactly as the element-wise repetition arranges: times
# recycled across the input, zero answering the empty string, negative
# values the invalid-times error.
strrep <- function(x, times) {
    if (any(times < 0)) stop("invalid 'times' value")
    n <- max(length(x), length(times))
    times <- rep_len(times, n)
    x <- rep_len(x, n)
    out <- vapply(seq_len(n), function(i) paste(rep(x[i], times[i]), collapse = ""), character(1))
    ## GNU's encoding propagation exactly — bytes-encoded input answers
    ## bytes-encoded output when the repetition keeps non-ASCII bytes.
    if (any(Encoding(x) == "bytes")) {
        marks <- character(n)
        for (i in seq_len(n)) {
            inenc <- Encoding(x[i])
            has_high <- any(as.numeric(charToRaw(out[i])) >= 128)
            marks[i] <- if (inenc == "bytes" && has_high) "bytes" else Encoding(out[i])
        }
        if (any(marks == "bytes")) Encoding(out) <- marks
    }
    out
}


