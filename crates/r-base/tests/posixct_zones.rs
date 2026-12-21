#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn positional_zone_overrides_dst_hints_and_missing_instants_have_no_era() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        Sys.setenv(TZ="Australia/Melbourne")
        lt <- .POSIXlt(list(sec = c(-Inf, 0, NaN, NA, Inf), min = 45L, hour = 21L,
                            mday = 6L, mon = 0:11, year = 116L, wday = 2L, yday = 340L, isdst = 1L))
        ct <- as.POSIXct(lt,"UTC")
        stopifnot(identical(ct,as.POSIXct(tz="UTC",x=lt)),
                  identical(attr(ct,"tzone"),"UTC"),
                  identical(format(ct),format(as.POSIXlt(ct))),
                  identical(format(ct),format(balancePOSIXlt(lt))))
        stopifnot(identical(ct, as.POSIXct(ct, origin=stop("unused origin"))),
                  identical(ct, as.POSIXct(as.POSIXlt(ct), {gc(); "UTC"})))
        for (z in c("GMT", "UTC", "Etc/UTC", "Australia/Melbourne")) {
            fixed <- z %in% c("UTC","GMT")
            y <- as.POSIXlt(.POSIXct(c(NA,NaN,-Inf,Inf)),tz=z)
            stopifnot(identical(y$gmtoff,rep(if (fixed) 0L else NA_integer_,4L)),
                      identical(y$zone,rep(if (fixed) z else "",4L)),
                      all(y$isdst == -1L))
        }
    "#,
        )
        .unwrap();
}

#[test]
fn missing_and_infinite_text_timestamps_keep_the_same_zone_as_instants() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
for(z in c("GMT","UTC","Etc/UTC","Australia/Melbourne")) {
    fixed <- z %in% c("GMT","UTC")
    parsed <- strptime(c(NA, "bad", "2018-02-30"), "%Y-%m-%d", tz=z)
    fromText <- as.POSIXlt(c(NA, "Inf", "-Inf"), tz=z)
    for(y in list(parsed,fromText)) {
        stopifnot(identical(y$zone,rep(if(fixed) z else "",3L)),
                  identical(y$gmtoff,rep(if(fixed) 0L else NA_integer_,3L)),
                  all(y$isdst == -1L))
    }
    fromEpoch <- as.POSIXlt(.POSIXct(c(NA_real_,Inf,-Inf)),tz=z)
    stopifnot(identical(match(fromText,fromEpoch),1:3))
}
    "#,
        )
        .unwrap();
}
