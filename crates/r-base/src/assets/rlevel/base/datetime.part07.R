weekdays.POSIXt <- function(x, abbreviate = FALSE)
    format(x, ifelse(abbreviate, "%a", "%A"))

months.POSIXt <- function(x, abbreviate = FALSE)
    format(x, ifelse(abbreviate, "%b", "%B"))

quarters.POSIXt <- function(x, ...) {
    lt <- as.POSIXlt(x)
    paste0("Q", floor(lt$mon / 3) + 1)
}

