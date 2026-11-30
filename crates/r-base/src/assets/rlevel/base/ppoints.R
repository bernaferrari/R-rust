# GNU's ppoints exactly — the a-adjusted plotting positions exactly as the
# arrangement arranges.
ppoints <- function(n, a = if (n <= 10) 3/8 else 1/2, ...) {
    ((1:n) - a) / (n + (1 - a) - a)
}

