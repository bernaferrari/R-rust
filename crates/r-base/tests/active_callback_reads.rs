#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn active_callback_reads() {
    Session::new()
        .eval_script(
            r##"
hits <- 0L
install <- function(x) {
    p <- parent.frame()
    rm("FUN", envir = p)
    makeActiveBinding("FUN", function() {
        hits <<- hits + 1L
        gc()
        `[`
    }, p)
    x
}
stopifnot(identical(lapply(1:3, install), list(1L, 2L, 3L)), hits == 2L)
stopifnot(identical(vapply(1:3, install, 1L), 1:3), hits == 4L)

hits <- 0L
vary <- function(x) {
    p <- parent.frame()
    rm("FUN", envir = p)
    makeActiveBinding("FUN", function() {
        hits <<- hits + 1L
        if (hits == 1L) function(z) z + 1L else function(z) z * 10L
    }, p)
    x
}
stopifnot(identical(vapply(1:4, vary, 1L), c(1L, 3L, 30L, 40L)), hits == 3L)
probe <- function() {
    makeActiveBinding("pick", function() {
        stopifnot(identical(parent.frame(), .GlobalEnv))
        function(y) y + 1L
    }, environment())
    makeActiveBinding("length", function() {
        hits <<- hits + 1L
        99
    }, environment())
    makeActiveBinding("empty", list, environment())
    list(pick(4L), length(1:5), empty)
}
stopifnot(identical(probe(), list(5L, 5L, list())), hits == 4L)
"##,
        )
        .unwrap();
}
