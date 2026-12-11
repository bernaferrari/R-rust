cat(weekdays.Date(as.Date("2020-01-01")), "\n", sep = "")
cat(months.Date(as.Date("2020-01-01")), "\n", sep = "")
cat(quarters.Date(as.Date("2020-01-01")), "\n", sep = "")
cat(weekdays.Date(as.Date("2020-01-04")), "\n", sep = "")

dates <- as.Date(c("2020-03-01", "2020-09-02", NA))
cat(paste(months(dates, abbreviate = TRUE), collapse = "|"), "\n", sep = "")
cat(paste(weekdays(dates, abbreviate = TRUE), collapse = "|"), "\n", sep = "")
instants <- as.POSIXct(dates, tz = "UTC")
cat(paste(months(instants, abbreviate = TRUE), collapse = "|"), "\n", sep = "")
cat(paste(weekdays(instants, abbreviate = TRUE), collapse = "|"), "\n", sep = "")

old_tz <- Sys.getenv("TZ", unset = NA_character_)
Sys.setenv(TZ = "America/New_York")
late <- as.POSIXct("2020-01-01 23:30:00", tz = "America/New_York")
cat(format(as.Date(late, tz = "")), "|", format(as.Date(late, tz = "UTC")), "\n", sep = "")
if (is.na(old_tz)) Sys.unsetenv("TZ") else Sys.setenv(TZ = old_tz)

months.audit <- function(x, abbreviate = FALSE) if (abbreviate) "ok" else "full"
cat(months(structure(1, class = "audit"), TRUE), "\n", sep = "")
