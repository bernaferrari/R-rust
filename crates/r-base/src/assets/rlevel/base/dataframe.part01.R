# GNU's AsIs identity exactly as base defines it — the class wrapper
# shielding vectors from frame-column interpretation.
I <- function(x) structure(x, class = "AsIs")

