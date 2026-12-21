#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn balance_posixlt_tz_tables_seq_and_strptime_match_gnu() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"
## GNU datetime2.R and datetime4.R branch on the actual implementation.
## The internal timezone tables leave a blank DST abbreviation in zones
## with no DST history, and retain a historic abbreviation where one exists.
stopifnot(identical(sessionInfo()[["tzcode_type"]], "internal"))
kir <- strptime("2022-07-01", "%Y-%m-%d", tz = "Pacific/Kiritimati")
stopifnot(identical(attr(kir, "tzone"), c("Pacific/Kiritimati", "+14", "   ")),
          identical(kir$zone, "+14"), identical(kir$isdst, 0L))
lib <- strptime("1971-01-01", "%Y-%m-%d", tz = "Africa/Monrovia")
lt <- as.POSIXlt(as.POSIXct(lib))
stopifnot(identical(attr(lt, "tzone"), c("Africa/Monrovia", "GMT", "   ")),
          identical(lt$zone, "MMT"), identical(lt$gmtoff, -2670L))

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
    Session::try_new()
        .expect("initialize session")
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
    Session::try_new()
        .expect("initialize session")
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

#[test]
fn pinned_negative_dst_and_posixlt_year_limits() {
    let mut session = Session::try_new().expect("initialize session");
    // CI uses GNU zoneinfo 2026c on both the system and internal paths.
    let profile = if cfg!(all(target_os = "linux", target_env = "gnu")) {
        "glibc <- TRUE"
    } else {
        "glibc <- FALSE"
    };
    session.eval_script(profile).unwrap();
    session
        .eval_script(
            r#"
d <- as.Date(c("2000-02-29","2001-04-01"))
ct <- as.POSIXct(d, tz="Europe/Dublin")
lt <- as.POSIXlt(ct)
stopifnot(identical(lt$isdst,c(1L,0L)), identical(lt$gmtoff,c(0L,3600L)),
          identical(attr(lt,"tzone"),c("Europe/Dublin","IST","GMT")),
          identical(as.POSIXct(lt),ct))
midnight <- as.POSIXlt(d, tz="Europe/Dublin")
delta <- as.numeric(as.POSIXct(midnight)) - as.numeric(ct)
x <- as.POSIXlt(c("1900-01-01", "1900-01-01"), tz="UTC")
x$year <- .Machine$integer.max - (1901:1899)
instants <- as.vector(as.POSIXct(x))
stopifnot(identical(instants,as.vector(as.POSIXct(x,tz="Etc/UTC"))),
          identical(instants[1:2], c(67767976170460800,67767976201996800)))
if (glibc) {
    stopifnot(identical(delta,c(-3600,-3600)),instants[3] == 67767976233532800,
              identical(diff(instants), c(31536000,31536000)))
} else {
    stopifnot(identical(delta,c(0,-3600)),is.na(instants[3]))
}
"#,
        )
        .unwrap();
}

#[test]
fn oversized_posixlt_fields_warn_before_calendar_arithmetic() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
x <- as.POSIXlt("2000-01-01",tz="UTC")
check <- function(x, expected) {
    msg <- NULL
    y <- withCallingHandlers(as.numeric(as.POSIXct(x)), warning=function(w) {
        msg <<- conditionMessage(w)
        gc()
        invokeRestart("muffleWarning")
    })
    stopifnot(identical(msg, "NAs introduced by coercion to integer range"),
              identical(y, expected))
}
x$mon <- c(1e30,-1e30,0.5,1)
check(x,c(NA_real_,NA_real_,946684800,949363200))
x$mon <- 0L
x$mday <- c(1e30,-1e30,1,1000001,1000000)
check(x,c(NA_real_,NA_real_,946684800,NA_real_,87346598400))
x$mday <- 1L
x$year <- c(1e30,-1e30,100,101)
check(x,c(NA_real_,NA_real_,946684800,978307200))
"#,
        )
        .unwrap();
}

#[test]
fn posixlt_range_warnings_report_the_method_and_original_arguments() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
x <- as.POSIXlt("2000-01-01",tz="UTC")
x$mon <- c(1e30,-1e30,0.5,1)
x$mday <- 1e30
f <- as.POSIXct
check <- function(expr, expected) {
    calls <- list()
    withCallingHandlers(invisible(expr),warning=function(w) {
        gc()
        calls <<- c(calls, list(conditionCall(w)))
        invokeRestart("muffleWarning")
    })
    stopifnot(identical(calls,list(expected,expected)))
}
check(as.numeric(as.POSIXct(x)), quote(as.POSIXct.POSIXlt(x)))
check(f(tz="Etc/UTC",x=x), quote(as.POSIXct.POSIXlt(tz="Etc/UTC",x=x)))
check(base::as.POSIXct(x), quote(as.POSIXct.POSIXlt(x)))
"#,
        )
        .unwrap();
}

#[test]
fn strptime_compact_dates_rfc822_offsets_and_recycled_names() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
offset <- function(z) strptime(paste0("20220101",z),"%Y%m%d%z",tz="UTC")
valid <- c("+0000","+0230"," +0100","-1259","+0001","+1400","-1400","+0230extra")
stopifnot(identical(format(offset(valid),"%Y-%m-%d %H:%M:%S"),
    c("2022-01-01 00:00:00", "2021-12-31 21:30:00", "2021-12-31 23:00:00",
      "2022-01-01 12:58:48", "2021-12-31 23:59:24", "2021-12-31 10:00:00",
      "2022-01-01 14:00:00", "2021-12-31 21:30:00")))
invalid <- c("+1","+01","+130","+01:30","+1:30","+1260","+0199","Z","z","UTC","0800","-00","+110a")
stopifnot(all(is.na(offset(invalid))))
seen <- character()
bad <- withCallingHandlers(offset(c("+1401","-1459","+1560")),
    warning=function(w) {
        seen <<- c(seen,conditionMessage(w))
        invokeRestart("muffleWarning")
    })
stopifnot(all(is.na(bad)),identical(seen,rep("values for %z outside +/-1400 are an error",2)))
x <- c(foo="2022-01-01",bar="2022-10-03")
z <- strptime(x,rep("%Y-%m-%d",5),tz="UTC")
stopifnot(identical(format(z,"%Y-%m-%d"),rep(x,length.out=5)),
          length(strptime(character(),rep("%Y-%m-%d",5),tz="UTC"))==0L)
"#,
        )
        .unwrap();
}
