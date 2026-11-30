## GNU's weekday/month/quarter methods exactly — the names riding the
## POSIXlt decomposition exactly as the arrangements arrange.
weekdays.POSIXt <- function(x, abbreviate = FALSE) {
    lt <- as.POSIXlt(x)
    names <- c("Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday")
    out <- names[lt$wday + 1]
    if (abbreviate) substr(out, 1, 3) else out
}
months.POSIXt <- function(x, abbreviate = FALSE) {
    lt <- as.POSIXlt(x)
    names <- c("January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December")
    out <- names[lt$mon + 1]
    if (abbreviate) substr(out, 1, 3) else out
}
quarters.POSIXt <- function(x, ...) {
    lt <- as.POSIXlt(x)
    paste0("Q", floor(lt$mon / 3) + 1)
}

