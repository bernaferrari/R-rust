# GNU's decompose exactly — the centered moving-average trend and the
# per-period seasonal figures exactly as the additive lattice arranges.
decompose <- function(x, type = c("additive", "multiplicative"), filter = NULL) {
    type <- match.arg(type, c("additive", "multiplicative"))
    l <- length(x)
    f <- frequency(x)
    if (is.null(filter)) {
        filter <- if (f %% 2 == 0) c(0.5, rep_len(1, f - 1), 0.5) / f else rep_len(1, f) / f
    }
    trend <- filter(x, filter)
    season <- if (type == "additive") x - trend else x / trend
    periods <- l %/% f
    index <- seq.int(1, l, by = f) - 1
    figure <- numeric(f)
    for (i in 1:f) figure[i] <- mean(season[index + i], na.rm = TRUE)
    figure <- if (type == "additive") figure - mean(figure) else figure / mean(figure)
    seasonal <- ts(rep(figure, periods + 1)[seq_len(l)], start = start(x), frequency = f)
    structure(list(x = x, seasonal = seasonal, trend = trend,
                   random = if (type == "additive") x - seasonal - trend else x / seasonal / trend,
                   figure = figure, type = type),
              class = "decomposed.ts")
}

