## GNU's diff.Date exactly — day differences riding the difftime
## arrangement exactly as the method arranges.
diff.Date <- function(x, lag = 1, differences = 1, ...) {
    r <- diff(as.numeric(x), lag = lag, differences = differences)
    structure(r, units = "days", class = "difftime")
}

