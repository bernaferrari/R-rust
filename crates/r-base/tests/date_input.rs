#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn date_and_strptime_dispatch_coercion_and_internal_contract() {
    Session::try_new().expect("initialize session").eval_script(r#"
n <- 0L
get_date <- function() { n <<- n+1L; factor("2000-01-02") }
stopifnot(identical(as.numeric(as.Date(get_date())),10958), n == 1L,
          identical(as.numeric(as.Date(ordered(c("2000-01-01",NA,"1999-12-31")))), c(10957,NA,10956)),
          identical(as.numeric(as.Date(format="%d-%m-%Y",x=factor("02-01-2000"))),10958),
          identical(as.Date(factor("bad"),optional=TRUE),as.Date(NA)),
          identical(as.Date(factor()),as.Date(NULL)),
          is.null(names(as.Date(factor(c(a="2000-01-02"))))))
stopifnot(identical(tryCatch(as.Date(factor("bad")),error=conditionMessage),
                    "character string is not in a standard unambiguous format"))
x <- strptime(31:33, "%j")
stopifnot(length(x)==3L,!is.na(x),identical(x$mon,c(0L,1L,1L)),
          identical(x$mday,c(31L,1L,2L)),
          identical(strptime(format="%j",x=31:33),x))
z <- strptime(c(a=31L,b=32L),rep("%j",5))
stopifnot(identical(names(z),c("a","b","a","b","a")))
as.character.clock <- function(x, ...) { gc(); c("031","032") }
y <- strptime(structure(c(a=1L,b=2L), class="clock"), "%j")
stopifnot(identical(names(y),c("a","b")), identical(y$mday, c(31L,1L)),
          identical(strptime(c("Inf","-Inf"),"%j")$sec,c(Inf,-Inf)),
          identical(strptime(factor(c(31,32,NA)), "%j")$mday,c(31L,1L,NA_integer_)),
          length(strptime(character(), "%Z"))==0L)
stopifnot(identical(tryCatch(.Internal(strptime(31:33,"%j","")),error=conditionMessage),"invalid 'x' argument"),
          identical(tryCatch(strptime("x","%Y",tz=1),error=conditionMessage),"invalid 'tz' value"),
          identical(tryCatch(.Internal(strptime("x","%Y")),error=conditionMessage),"2 arguments passed to .Internal(strptime) which requires 3"))
w <- NULL
invisible(withCallingHandlers(strptime("2023-366",tz="UTC",format="%Y-%j"),
          warning=function(cnd) {w <<- conditionCall(cnd); invokeRestart("muffleWarning")}))
stopifnot(identical(w, quote(strptime("2023-366",tz="UTC",format="%Y-%j"))))
"#).unwrap();
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
#[test]
fn bundled_zoneinfo_warns_before_scanning_even_empty_input() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
msg <- function(tz) tryCatch({strptime(character(), "%Z", tz); NULL}, warning=conditionMessage)
stopifnot(identical(msg("Bad/Zone"), "unknown timezone 'Bad/Zone'"),
          identical(msg(NA_character_), "unknown timezone 'NA'"),
          is.null(msg("UTC")), is.null(msg("Europe/London")))
"#,
        )
        .unwrap();
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
#[test]
fn bundled_unknown_zones_use_posix_fixed_offsets_or_gmt() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
check <- function(tz, abbr, offset) {
    x <- suppressWarnings(strptime("2024-01-01", "%F", tz))
    y <- suppressWarnings(strptime("2024-01-01", "%Y-%m-%d", tz))
    stopifnot(identical(x,y), identical(attr(x,"tzone"), c(tz,abbr,"   ")),
              identical(x$zone, abbr), is.na(x$gmtoff))
    lt <- suppressWarnings(as.POSIXlt(.POSIXct(0, "UTC"), tz=tz))
    stopifnot(identical(lt$zone, abbr), lt$gmtoff == offset,
              suppressWarnings(as.numeric(as.POSIXct(x, tz=tz))) == 1704067200 - offset)
}
check("Europa/Bad","GMT",0)
check("ABC3","ABC",-10800)
check("GMT+5","GMT",-18000)
check("UTC-04","UTC",14400)
check("<+07>-7","+07",25200)
check("XXX01:02:03","XXX",-3723)
check("XYZ168","GMT",0)
check("XYZ3:60","GMT",0)
check("Bad/Zone+1","Bad_Zone",-3600)
"#,
        )
        .unwrap();
}
