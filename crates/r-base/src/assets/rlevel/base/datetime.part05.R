# GNU's seq.POSIXt exactly — the time sequence arrangement exactly as
# the unit stepping arranges.
seq.POSIXt <- function(from, to, by, length.out = NULL, ...) {
    start <- as.numeric(from)
    step <- if (is.character(by)) {
        unit <- by
        if (unit %in% c("day", "days")) 86400
        else if (unit %in% c("hour", "hours")) 3600
        else if (unit %in% c("min", "mins", "minute", "minutes")) 60
        else if (unit %in% c("week", "weeks")) 604800
        else 1
    } else as.numeric(by)
    vals <- if (!is.null(length.out)) {
        start + (0:(length.out - 1)) * step
    } else {
        end <- as.numeric(to)
        n <- floor((end - start) / step + 1e-9) + 1
        start + (0:(n - 1)) * step
    }
    structure(vals, class = c("POSIXct", "POSIXt"), tzone = attr(from, "tzone"))
}
