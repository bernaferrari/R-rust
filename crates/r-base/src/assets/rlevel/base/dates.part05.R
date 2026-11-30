## GNU's seq.Date exactly — numeric by stepping epoch days directly,
## character periods riding the seq dispatch lattice exactly as the
## arrangement arranges.
seq.Date <- function(from, to, by, length.out = NULL, ...) {
    if (missing(by)) by <- 1
    if (is.character(by)) {
        return(seq(from, to, by = by, length.out = length.out))
    }
    fdays <- as.numeric(from)
    if (!missing(to) && !is.null(to)) {
        tdays <- as.numeric(to)
        out <- seq(fdays, tdays, by = by)
    } else if (!is.null(length.out)) {
        out <- fdays + (0:(length.out - 1)) * by
    } else {
        out <- fdays
    }
    ## GNU's double lattice exactly — epoch days riding double precision
    ## exactly as Date objects arrange, integer input never degrading
    ## the POSIXlt conversion to the seconds interpretation.
    structure(as.numeric(out), class = "Date")
}

