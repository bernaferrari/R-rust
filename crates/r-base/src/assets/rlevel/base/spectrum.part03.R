# GNU's spec.ar exactly — the AR spectrum over the frequency lattice.
spec.ar <- function(x, n.freq, order = NULL, plot = TRUE,
                    na.action = na.fail, method = "yule-walker", ...) {
    if (!is.list(x)) {
        xfreq <- frequency(as.ts(x))
        nser <- 1
        x <- ar(x, is.null(order), order)
    } else {
        xfreq <- x$frequency
        nser <- 1
    }
    order <- x$order
    if (missing(n.freq)) n.freq <- 500
    freq <- seq.int(0, 0.5, length.out = n.freq)
    var.p <- as.vector(x$var.pred)
    if (order >= 1) {
        cs <- outer(freq, 1:order, function(x, y) cos(2 * pi * x * y)) %*% x$ar
        sn <- outer(freq, 1:order, function(x, y) sin(2 * pi * x * y)) %*% x$ar
        spec <- var.p / (xfreq * ((1 - cs)^2 + sn^2))
    } else {
        spec <- rep(var.p / xfreq, length(freq))
    }
    structure(list(freq = freq * xfreq, spec = drop(spec), coh = NULL, phase = NULL,
                   n.used = x$n.used, series = "x",
                   method = paste0("AR (", order, ") spectrum ")),
              class = "spec")
}


