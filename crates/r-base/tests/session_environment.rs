#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn interleaved_sessions_own_parser_flags_sequence_warnings_and_timezone() {
    let host = ["_R_USE_PIPEBIND_", "TZ", "RPORT_EOTC"];
    let before = host.map(std::env::var_os);
    let mut left = Session::try_new().expect("initialize session");
    let mut right = Session::try_new().expect("initialize session");
    let setup = r##"
pipeval <- function() tryCatch(eval(parse(text = "4 |> x => sqrt(x)")), error = function(e) "disabled")
invisible(Sys.unsetenv("_R_USE_PIPEBIND_"))
stopifnot(identical(pipeval(), "disabled"))
invisible(Sys.setenv("_R_USE_PIPEBIND_" = "1"))
stopifnot(identical(pipeval(), "disabled"))
seq_probe <- function() {
    seen <- 0L
    value <- withCallingHandlers(sequence(2, from = 4:6), warning = function(w) {
        seen <<- seen + 1L
        invisible(gc())
        invokeRestart("muffleWarning")
    })
    stopifnot(identical(value, 4:5))
    seen
}
stopifnot(identical(seq_probe(), 1L), identical(seq_probe(), 0L))
"##;
    left.eval_script(setup).unwrap();
    left.eval_script(
        r##"
invisible(Sys.setenv("_R_USE_PIPEBIND_" = "TRUE"))
stopifnot(identical(pipeval(), 2))
invisible(Sys.unsetenv("_R_USE_PIPEBIND_"))
invisible(gc())
stopifnot(identical(pipeval(), 2))
invisible(Sys.setenv(TZ = "UTC", RPORT_EOTC = "left"))
instant <- function() as.numeric(as.POSIXct("2020-01-15 12:00:00"))
stopifnot(identical(instant(), 1579089600))
"##,
    )
    .unwrap();
    right.eval_script(setup).unwrap();
    right
        .eval_script(
            r##"
invisible(Sys.setenv(TZ = "America/New_York", RPORT_EOTC = "right"))
instant <- function() as.numeric(as.POSIXct("2020-01-15 12:00:00"))
stopifnot(identical(instant(), 1579107600))
"##,
        )
        .unwrap();
    left.eval_script(
        r#"
        stopifnot(identical(pipeval(), 2), identical(seq_probe(), 0L),
                  identical(Sys.getenv("RPORT_EOTC"), "left"),
                  identical(instant(), 1579089600))
    "#,
    )
    .unwrap();
    assert_eq!(host.map(std::env::var_os), before);
}
