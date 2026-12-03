# GNU's ts machinery exactly — the tsp attribute lattice carrying start,
# end and frequency with the class marker.
ts <- function(data = NA, start = 1, end = numeric(), frequency = 1,
               deltat = 1, ts.eps = getOption("ts.eps"),
               class = if (nseries > 1) c("mts", "ts", "matrix", "array") else "ts",
               names = if (!is.null(dimnames(data))) colnames(data)
                       else paste("Series", seq(nseries))) {
    if (is.matrix(data)) {
        nseries <- ncol(data)
        ndata <- nrow(data)
        dimnames(data) <- list(NULL, names)
    } else {
        nseries <- 1
        ndata <- length(data)
    }
    ## GNU's observation requirement exactly — empty series never form.
    if (ndata == 0) stop("'ts' object must have one or more observations")
    if (missing(frequency)) frequency <- 1 / deltat
    else if (missing(deltat)) deltat <- 1 / frequency
    if (!missing(start)) start <- as.numeric(start)
    if (length(start) > 1) start <- start[1] + (start[2] - 1) / frequency
    if (!missing(end)) end <- as.numeric(end)
    if (length(end) > 1) end <- end[1] + (end[2] - 1) / frequency
    if (missing(end)) end <- start + (ndata - 1) / frequency
    else if (missing(start)) start <- end - (ndata - 1) / frequency
    attr(data, "tsp") <- c(start, end, frequency)
    ## GNU's class lattice exactly — matrix series default through the
    ## mts/ts/matrix/array chain, explicit class = NULL or "none" suppressing
    ## the attribute exactly as the constructor arranges.
    if (!is.null(class) && class[[1]] != "none") attr(data, "class") <- class
    data
}
is.ts <- function(x) inherits(x, "ts") && length(x) > 0
