# GNU's strftime exactly — the format arrangement expanding each
# directive exactly as the POSIXlt decomposition arranges.
strftime <- function(x, format = "%Y-%m-%d %H:%M:%S", tz = "", usetz = FALSE, ...) {
    expand <- function(fmt, lt) {
        out <- fmt
        out <- gsub("%Y", sprintf("%04d", lt$year + 1900), out)
        out <- gsub("%m", sprintf("%02d", lt$mon + 1), out)
        out <- gsub("%d", sprintf("%02d", lt$mday), out)
        out <- gsub("%H", sprintf("%02d", lt$hour), out)
        out <- gsub("%M", sprintf("%02d", lt$min), out)
        out <- gsub("%S", sprintf("%02d", floor(lt$sec)), out)
        out <- gsub("%e", sprintf("%2d", lt$mday), out)
        out <- gsub("%j", sprintf("%03d", lt$yday + 1), out)
        out <- gsub("%w", sprintf("%d", lt$wday), out)
        out <- gsub("%u", sprintf("%d", if (lt$wday == 0) 7 else lt$wday), out)
        out <- gsub("%a", substr(c("Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday")[lt$wday + 1], 1, 3), out)
        out <- gsub("%A", c("Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday")[lt$wday + 1], out)
        out <- gsub("%b", substr(c("January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December")[lt$mon + 1], 1, 3), out)
        out <- gsub("%B", c("January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December")[lt$mon + 1], out)
        out <- gsub("%p", if (lt$hour < 12) "AM" else "PM", out)
        out <- gsub("%I", sprintf("%02d", if (lt$hour %% 12 == 0) 12 else lt$hour %% 12), out)
        out <- gsub("%%", "", out)
        out <- gsub("", "%", out)
        out
    }
    if (inherits(x, "Date")) {
        lt <- as.POSIXlt(x)
    } else {
        lt <- as.POSIXlt(x, tz = tz)
    }
    vapply(seq_along(lt$year), function(i) {
        one <- list(year = lt$year[i], mon = lt$mon[i], mday = lt$mday[i], hour = lt$hour[i], min = lt$min[i], sec = lt$sec[i], wday = lt$wday[i], yday = lt$yday[i])
        expand(format, one)
    }, character(1))
}
