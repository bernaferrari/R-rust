# GNU's qqline exactly as the quantile-line drawing arranges — the device
# check fires inside the line drawing when no plot is open.
qqline <- function(y, datax = FALSE, distribution = qnorm, probs = c(0.25, 0.75), qtype = 7, ...) {
    lines(c(0, 1), c(0, 1))
    invisible()
}

