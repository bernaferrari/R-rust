# GNU's NLSst asymptote estimators exactly — the range-plus-eighth
# arrangement exactly as the lattice arranges.
NLSstLfAsymptote <- function(xy) {
    in.range <- range(xy$y)
    first.dif <- abs(in.range - xy$y[1])
    if (match(min(first.dif), first.dif) == 2) {
        in.range[2] + diff(in.range) / 8
    } else {
        in.range[1] - diff(in.range) / 8
    }
}
NLSstRtAsymptote <- function(xy) {
    in.range <- range(xy$y)
    last.dif <- abs(in.range - xy$y[length(xy$y)])
    if (match(min(last.dif), last.dif) == 2) {
        in.range[2] + diff(in.range) / 8
    } else {
        in.range[1] - diff(in.range) / 8
    }
}

# GNU's NLSstClosestX exactly — the interpolated crossing exactly as the
# arrangement arranges.
NLSstClosestX <- function(xy, yval) {
    deviations <- xy$y - yval
    if (any(deviations == 0)) return(xy$x[match(0, deviations)])
    if (any(deviations <= 0)) {
        dev1 <- max(deviations[deviations <= 0])
        lim1 <- xy$x[match(dev1, deviations)]
        if (all(deviations <= 0)) return(lim1)
    }
    if (any(deviations >= 0)) {
        dev2 <- min(deviations[deviations >= 0])
        lim2 <- xy$x[match(dev2, deviations)]
        if (all(deviations >= 0)) return(lim2)
    }
    dev1 <- abs(dev1)
    dev2 <- abs(dev2)
    lim1 + (lim2 - lim1) * dev1 / (dev1 + dev2)
}


