# GNU's mean methods exactly as the unclass-mean-reclass arrangement.
mean.Date <- function(x, ...) structure(mean(unclass(x), ...), class = "Date")
