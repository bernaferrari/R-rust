# GNU's qqplot exactly — the sorted-quantile pairing exactly as the
# arrangement arranges.
qqplot <- function(x, y, plot.it = FALSE, ...) {
    list(x = sort(x), y = sort(y))
}

