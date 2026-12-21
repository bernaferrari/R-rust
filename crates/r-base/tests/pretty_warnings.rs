#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn pretty_clamps_and_signals_extreme_cells_in_gnu_order() {
    Session::try_new().expect("initialize session").eval_script(r##"
collect <- function(expr) {
    messages <- calls <- character()
    value <- withCallingHandlers(expr, warning = function(w) {
        messages <<- c(messages, conditionMessage(w))
        calls <<- c(calls, as.character(conditionCall(w)[[1L]]))
        invisible(gc())
        invokeRestart("muffleWarning")
    })
    list(messages = messages, calls = calls, value = value)
}
huge <- collect(pretty(c(-1.797e308, 2^1023.9), 2))
tiny <- collect(.pretty(c(0, 1e-319), 3L, bounds = FALSE))
older <- collect(.pretty(c(0, 1e-319), 3L, f.min = 20))
both <- collect(.pretty(c(-1.5e308, 1.5e308), n = 1))
stopifnot(
    identical(huge$messages, "R_pretty(): very large range 'cell'=1.74e+308, decreased to 1.43815e+308"),
    identical(huge$calls, "pretty.default"), length(huge$value) == 3L, is.finite(huge$value),
    identical(tiny$messages, "R_pretty(): very small range 'cell'=3.33e-320, increased to 2.122e-314"),
    identical(tiny$calls, ".pretty"), identical(tiny$value$unit, 2e-314),
    identical(older$messages, "R_pretty(): very small range 'cell'=3.33e-320, increased to 4.45015e-307"),
    identical(both$messages, c("R_pretty(): infinite range; *ndiv=1, should have ndiv >= 2",
                               "R_pretty(): very large range 'cell'=inf, decreased to 1.43815e+308")),
    identical(both$calls, c(".pretty", ".pretty")),
    !length(collect(.pretty(c(0, 2^-1074), 3L))$messages),
    !length(collect(pretty(c(1, 2)))$messages))
"##).unwrap();
}
