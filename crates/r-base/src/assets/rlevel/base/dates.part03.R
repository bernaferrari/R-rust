weekdays <- function(x, abbreviate) UseMethod("weekdays")
months <- function(x, abbreviate) UseMethod("months")
quarters <- function(x, abbreviate) UseMethod("quarters")

weekdays.Date <- function(x, abbreviate = FALSE)
    format(x, ifelse(abbreviate, "%a", "%A"))

months.Date <- function(x, abbreviate = FALSE)
    format(x, ifelse(abbreviate, "%b", "%B"))

quarters.Date <- function(x, abbreviate = FALSE) {
    lt <- as.POSIXlt(x)
    mn <- lt$mon
    vapply(seq_along(mn), function(i) paste0("Q", floor(mn[i] / 3) + 1), character(1))
}
julian.Date <- function(x, origin = as.Date("1970-01-01"), ...) {
    structure(as.numeric(x) - as.numeric(origin), origin = origin, class = NULL)
}
