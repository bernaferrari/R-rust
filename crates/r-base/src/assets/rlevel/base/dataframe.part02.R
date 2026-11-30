# GNU's .set_row_names exactly as the compact row-name arrangement arranges.
.set_row_names <- function(n) {
    if (n <= 0) integer(0) else seq_len(n)
}

