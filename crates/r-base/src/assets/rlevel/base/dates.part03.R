# GNU's Date method lattice exactly — the calendar accessors decompose
# through the POSIXlt arrangement exactly as the method dispatch arranges.
weekdays.Date <- function(x, abbreviate = FALSE) {
    lt <- as.POSIXlt(x)
    wd <- lt$wday
    names_full <- c("Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday")
    vapply(seq_along(wd), function(i) names_full[wd[i] + 1], character(1))
}
months.Date <- function(x, abbreviate = FALSE) {
    lt <- as.POSIXlt(x)
    mn <- lt$mon
    names_full <- c("January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December")
    vapply(seq_along(mn), function(i) names_full[mn[i] + 1], character(1))
}
quarters.Date <- function(x, abbreviate = FALSE) {
    lt <- as.POSIXlt(x)
    mn <- lt$mon
    vapply(seq_along(mn), function(i) paste0("Q", floor(mn[i] / 3) + 1), character(1))
}
julian.Date <- function(x, origin = as.Date("1970-01-01"), ...) {
    structure(as.numeric(x) - as.numeric(origin), origin = origin, class = NULL)
}
