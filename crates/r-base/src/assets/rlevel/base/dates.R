## GNU's cut.Date exactly — week flooring to Monday, month and year to
## their firsts, the output a factor exactly as the arrangement arranges.
cut.Date <- function(x, breaks, start.on.monday = TRUE, ...) {
    lt <- as.POSIXlt(x)
    if (grepl("week", breaks)) {
        ## days since epoch floored to the Monday arrangement exactly as
        ## GNU arranges — epoch 1970-01-01 riding Thursday.
        days <- as.numeric(x)
        wday <- (days + 4) %% 7
        shift <- if (start.on.monday) (wday - 1) %% 7 else wday
        floored <- days - shift
        ## GNU's factor lattice exactly — the levels riding the ISO
        ## character rendering exactly as factor arranges.
        iso <- format(structure(floored, class = "Date"), "%Y-%m-%d")
        factor(iso, levels = unique(sort(iso)))
    } else if (grepl("month", breaks)) {
        ## Numeric multipliers such as "3 months" step from the month of
        ## the minimum observation exactly as cut.Date's seq(start, end,
        ## breaks) lattice arranges — they do not fall back to ordinary
        ## one-month bins.
        parts <- strsplit(breaks, " ", fixed = TRUE)[[1L]]
        step <- if (length(parts) == 2L) as.integer(parts[1L]) else 1L
        start <- as.POSIXlt(min(x, na.rm = TRUE))
        base_month <- start$year * 12L + start$mon
        month_index <- lt$year * 12L + lt$mon
        grouped <- base_month + ((month_index - base_month) %/% step) * step
        iso <- sprintf("%04d-%02d-01", grouped %/% 12L + 1900L, grouped %% 12L + 1L)
        factor(iso, levels = unique(sort(iso)))
    } else if (grepl("quarter", breaks)) {
        ## GNU's quarter lattice exactly — months flooring to the
        ## quarter-start arrangement exactly as the method arranges.
        qmon <- (lt$mon %/% 3) * 3
        iso <- sprintf("%04d-%02d-01", lt$year + 1900, qmon + 1)
        factor(iso, levels = unique(sort(iso)))
    } else if (grepl("year", breaks)) {
        ## Numeric year multipliers step from the minimum observation's
        ## year exactly as cut.Date's seq(start, end, breaks) lattice
        ## arranges.
        parts <- strsplit(breaks, " ", fixed = TRUE)[[1L]]
        step <- if (length(parts) == 2L) as.integer(parts[1L]) else 1L
        start <- as.POSIXlt(min(x, na.rm = TRUE))
        grouped <- start$year + ((lt$year - start$year) %/% step) * step
        iso <- sprintf("%04d-01-01", grouped + 1900)
        factor(iso, levels = unique(sort(iso)))
    } else if (grepl("day", breaks)) {
        iso <- format(x, "%Y-%m-%d")
        factor(iso, levels = unique(sort(iso)))
    } else {
        stop("invalid break specification")
    }
}

## GNU's Date conversion methods exactly — epoch seconds flooring to
## days exactly as the arrangements arrange.
as.Date.POSIXct <- function(x, tz = "UTC", ...) {
    if (tz %in% c("UTC", "GMT", "Etc/UTC", "Etc/GMT", "UTC0", "UTC+0", "UTC-0", "GMT0", "GMT+0", "GMT-0")) {
        return(structure(floor(as.numeric(x) / 86400), class = "Date"))
    }
    if (!nzchar(tz)) tz <- Sys.getenv("TZ", unset = "UTC")
    out <- as.Date(format(x, "%Y-%m-%d", tz = tz))
    names(out) <- names(x)
    out
}
as.Date.POSIXlt <- function(x, ...) {
    lt <- as.POSIXlt(x)
    out <- numeric(length(lt$year))
    for (i in seq_along(lt$year)) {
        out[i] <- as.numeric(as.Date(sprintf("%04d-%02d-%02d", lt$year[i] + 1900, lt$mon[i] + 1, lt$mday[i])))
    }
    structure(out, class = "Date")
}

