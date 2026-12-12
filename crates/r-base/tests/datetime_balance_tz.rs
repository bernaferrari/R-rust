#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn balance_posixlt_tz_tables_seq_and_strptime_match_gnu() {
    let mut session = Session::new();
    let output = session
        .eval_script(
            r#"
## 1. Pacific/Fiji and historical/tail tz tables
x4 <- strptime("2022-07-01", "%Y-%m-%d", tz = "Pacific/Fiji")
stopifnot(identical(attr(x4, "tzone"), c("Pacific/Fiji", "+12", "+13")))
stopifnot(identical(format(x4, usetz = TRUE), "2022-07-01 +12"))
xau <- as.POSIXlt(as.POSIXct("2000-02-29", tz = "UTC"), tz = "Pacific/Auckland")
stopifnot(identical(xau$zone, "NZDT"), identical(xau$gmtoff, 46800L))
xdub <- as.POSIXlt(as.POSIXct("2050-07-15", tz = "UTC"), tz = "Europe/Dublin")
stopifnot(identical(xdub$zone, "IST"), identical(xdub$gmtoff, 3600L))

## 2. Extreme Date overflow -> NA (not "00NA-NA-NA")
ext <- format(as.Date(c(7e11, 8e11, -7e11, -8e11)))
stopifnot(identical(ext, c("1916536874-11-22", NA, "-1916532935-02-09", NA)))

## 3. POSIXlt names, $<-.POSIXlt clearing balanced, and balancePOSIXlt recycling
x <- seq(as.Date("2022-09-01"), by = "weeks", length = 10)
names(x) <- paste("week", 1:10)
xl <- as.POSIXlt(x)
x2 <- xl[1:5]
x2$year <- xl$year[1:3]
stopifnot(is.null(attr(x2, "balanced")))
stopifnot(identical(names(format(x2)), c("week 1", "week 2", "week 3", NA, NA)))
b2 <- balancePOSIXlt(x2)
stopifnot(isTRUE(attr(b2, "balanced")))
stopifnot(identical(names(b2), c("week 1", "week 2", "week 3", "week 1", "week 2")))

## 4. as.character.POSIXt pre-1000 years & Date default origin
cm <- as.POSIXlt(ISOdate(774, 7, 10))
stopifnot(identical(as.character(cm), "774-07-10 12:00:00"))
stopifnot(identical(as.Date(20000), as.Date(20000, origin = "1970-01-01")))
stopifnot(identical(as.character(as.Date(20000)), "2024-10-04"))

## 5. seq.Date / seq.POSIXt optional `from` & integer preservation
from <- as.Date("2024-01-02")
to <- as.Date("2024-03-04")
stopifnot(identical(seq(to = to, length.out = 4L), structure(19783:19786, class = "Date")))
stopifnot(identical(seq(from, length.out = 4L), structure(19724:19727, class = "Date")))

## 6. strptime %U %w with week 0 (PR#19124) and as.POSIXct({}) integer(0)
lt <- strptime(paste("2026", c("0", "01"), "0"), "%Y %U %w", tz = "UTC")
stopifnot(!is.na(lt), identical(lt[1], lt[2]), identical(format(lt[1]), "2026-01-04"))
stopifnot(identical(integer(0), as.vector(as.POSIXct({}))))

## 7. Summary.Date / Summary.POSIXct finite = TRUE
d <- .Date(c(10, 12, Inf))
stopifnot(identical(range(d, finite = TRUE), .Date(c(10, 12))))

cat("OK\n")
"#,
        )
        .expect("datetime balance/tz/seq regression suite");
    assert_eq!(output, "OK\n");
}

#[test]
fn olson_names_and_non_hour_transitions_use_the_pinned_zone_database() {
    Session::new()
        .eval_script(
            r#"
        zones <- OlsonNames()
        stopifnot(length(zones) == 597L, identical(attr(zones, "Version"), "2026c"),
                  all(c("Australia/Lord_Howe","Asia/Kathmandu","Pacific/Chatham",
                        "America/Sao_Paulo","US/Eastern") %in% zones))
        dates <- as.POSIXct(c("2001-03-20","2001-04-03","2026-01-01","2026-07-01",
                             "2050-01-01","2050-07-01"), tz="UTC")
        clock <- function(tz) format(dates, format="%H:%M %Z", tz=tz)
        ny <- clock("America/New_York")
        stopifnot(identical(ny, clock("US/Eastern")),
                  identical(ny[1:2],c("19:00 EST","20:00 EDT")),
                  identical(clock("Australia/Lord_Howe"),
                            rep(c("11:00 +11","10:30 +1030"),3)),
                  identical(clock("Asia/Kathmandu"),rep("05:45 +0545",6)))
    "#,
        )
        .unwrap();
}

#[test]
fn day_of_year_without_year_fills_calendar_fields() {
    Session::new()
        .eval_script(
            r#"
        x <- strptime(c("346 23 40","347 0 10"),"%j %H %M",tz="UTC")
        stopifnot(all(x$mon==11),diff(x$mday)==1,identical(x$yday,c(345L,346L)))
        leap <- strptime(c("2024-060","2025-060","2024-366"),"%Y-%j",tz="UTC")
        stopifnot(identical(leap$mon,c(1L,2L,11L)),identical(leap$mday,c(29L,1L,31L)))
    "#,
        )
        .unwrap();
}
