# GNU's stl exactly — the seasonal-trend decomposition orchestration over
# the transliterated core, with the window/degree discipline and the
# periodic seasonal averaging.
stl <- function(x, s.window, s.degree = 0, t.window = NULL, t.degree = 1,
                l.window = NULL, l.degree = t.degree, s.jump = NULL, t.jump = NULL,
                l.jump = NULL, robust = FALSE, inner = if (robust) 1 else 2,
                outer = if (robust) 15 else 0, na.action = na.fail) {
    nextodd <- function(x) {
        x <- round(x)
        as.integer(if (x %% 2 == 0) x + 1 else x)
    }
    win.check <- function(k) max(3L, nextodd(k))
    x <- na.action(as.ts(x))
    if (is.matrix(x)) stop("only univariate series are allowed")
    n <- length(x)
    period <- frequency(x)
    if (period < 2 || n <= 2 * period) {
        stop("series is not periodic or has less than two periods")
    }
    periodic <- FALSE
    if (is.character(s.window)) {
        if (is.na(pmatch(s.window, "periodic"))) {
            stop("unknown string value for s.window")
        } else {
            periodic <- TRUE
            s.window <- 10 * n + 1
            s.degree <- 0
        }
    }
    if (is.null(t.window)) {
        t.window <- ceiling(1.5 * period / (1 - 1.5 / s.window))
    }
    if (is.null(l.window)) l.window <- period
    t.window <- win.check(t.window)
    s.window <- win.check(s.window)
    l.window <- win.check(l.window)
    if (is.null(s.jump)) s.jump <- ceiling(s.window / 10)
    if (is.null(t.jump)) t.jump <- ceiling(t.window / 10)
    if (is.null(l.jump)) l.jump <- ceiling(l.window / 10)
    z <- .stl_fit(as.numeric(x), period, s.window, t.window, l.window,
                  s.degree, t.degree, l.degree,
                  max(1L, as.integer(s.jump)), max(1L, as.integer(t.jump)),
                  max(1L, as.integer(l.jump)), as.integer(inner), as.integer(outer))
    rw <- z[[1]]
    seasonal <- z[[2]]
    trend <- z[[3]]
    if (periodic) {
        which.cycle <- cycle(x)
        seasonal <- tapply(seasonal, which.cycle, mean)[which.cycle]
    }
    y <- cbind(seasonal = seasonal, trend = trend,
               remainder = as.vector(x) - seasonal - trend)
    xtsp <- attr(x, "tsp")
    tsy <- ts(y, start = if (is.null(xtsp)) 1 else xtsp[1], frequency = period)
    res <- list(time.series = tsy, weights = rw,
                win = c(s = s.window, t = t.window, l = l.window),
                deg = c(s = s.degree, t = t.degree, l = l.degree),
                jump = c(s = s.jump, t = t.jump, l = l.jump),
                inner = inner, outer = outer)
    class(res) <- "stl"
    res
}


