#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn active_callback_reads() {
    Session::try_new()
        .expect("initialize session")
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

#[test]
fn complex_superassign_invokes_active_binding() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
backing <- c(10, 20, 30)
writes <- 0L
env <- new.env(parent = globalenv())
makeActiveBinding("x", function(v) {
    if (missing(v)) {
        backing
    } else {
        writes <<- writes + 1L
        backing <<- v
    }
}, env)
setter <- function() {
    x[2] <<- 99
}
environment(setter) <- env
setter()
stopifnot(
    bindingIsActive("x", env),
    identical(backing, c(10, 99, 30)),
    writes == 1L
)

locked_env <- new.env(parent = globalenv())
locked_env$y <- c(1, 2, 3)
lockBinding("y", locked_env)
locked_setter <- function() {
    y[1] <<- 42
}
environment(locked_setter) <- locked_env
err <- tryCatch(
    {
        locked_setter()
        ""
    },
    error = conditionMessage
)
stopifnot(
    grepl("locked binding", err),
    identical(locked_env$y, c(1, 2, 3))
)
"##,
        )
        .unwrap();
}

#[test]
fn env_double_bracket_assign_respects_active_and_locked() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
backing <- 1L
writes <- 0L
e <- new.env(parent = globalenv())
makeActiveBinding("x", function(v) {
    if (missing(v)) {
        backing
    } else {
        writes <<- writes + 1L
        backing <<- v
    }
}, e)
e[["x"]] <- 5
stopifnot(
    bindingIsActive("x", e),
    identical(backing, 5),
    writes == 1L
)

e[["y"]] <- 10
lockBinding("y", e)
err <- tryCatch(
    {
        e[["y"]] <- 20
        ""
    },
    error = conditionMessage
)
stopifnot(
    grepl("locked binding", err),
    identical(e[["y"]], 10)
)
"##,
        )
        .unwrap();
}

#[test]
fn local_complex_assign_invokes_active_binding() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
backing <- c(10, 20, 30)
writes <- 0L
f <- function() {
    makeActiveBinding("x", function(v) {
        if (missing(v)) {
            backing
        } else {
            writes <<- writes + 1L
            backing <<- v
        }
    }, environment())
    x[2] <- 99
    stopifnot(bindingIsActive("x", environment()))
}
f()
stopifnot(
    identical(backing, c(10, 99, 30)),
    writes == 1L
)
"##,
        )
        .unwrap();
}

#[test]
fn superassign_fallback_detached_env_respects_active_and_locked() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
backing <- 1
writes <- 0L
makeActiveBinding("g_active", function(v) {
    if (missing(v)) {
        backing
    } else {
        writes <<- writes + 1L
        backing <<- v
    }
}, .GlobalEnv)
g_locked <- 7
lockBinding("g_locked", .GlobalEnv)

detached <- new.env(parent = emptyenv())
detached[["<<-"]] <- get("<<-", baseenv())
set_active <- function() g_active <<- 42
environment(set_active) <- detached
set_active()
stopifnot(
    bindingIsActive("g_active", .GlobalEnv),
    !exists("g_active", envir = detached, inherits = FALSE),
    identical(backing, 42),
    writes == 1L
)

set_locked <- function() g_locked <<- 99
environment(set_locked) <- detached
err <- tryCatch(
    {
        set_locked()
        ""
    },
    error = conditionMessage
)
stopifnot(
    grepl("locked binding", err),
    !exists("g_locked", envir = detached, inherits = FALSE),
    identical(g_locked, 7)
)
"##,
        )
        .unwrap();
}
