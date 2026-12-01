# GNU's median.default exactly — the sort-and-average arrangement.
median.default <- function(x, na.rm = FALSE, ...) {
    if (na.rm) x <- x[!is.na(x)]
    n <- length(x)
    xs <- sort(x)
    half <- (n + 1) %/% 2
    if (n %% 2 == 1) xs[half] else mean(xs[half:(half + 1)])
}


