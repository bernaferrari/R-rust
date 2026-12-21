#![forbid(unsafe_code)]
use r_base::session::Session;
#[test]
fn control_conditions_and_while_test_jumps_match_gnu() {
    Session::try_new().expect("initialize session").eval_script(r#"
check <- function(x, expected) {
    yes <- quote(1L)
    no <- quote(0L)
    direct <- tryCatch(if(x) 1L else 0L,error=conditionMessage)
    indirect <- tryCatch(do.call("if",list(quote(x),yes,no)),error=conditionMessage)
    out <- 0L
    directWhile <- tryCatch({ while(x) {out <- 1L; break}; out },error=conditionMessage)
    out <- 0L
    indirectWhile <- tryCatch({ do.call("while",list(quote(x),quote({out <- 1L; break}))); out },error=conditionMessage)
    stopifnot(identical(direct,expected),identical(indirect,expected),
              identical(directWhile,expected),identical(indirectWhile,expected))
}
for(x in list(NULL,logical(),complex(),list(),new.env())) check(x,"argument is of length zero")
for(x in list(c(TRUE,FALSE),list(1L,2L),quote(a+b))) check(x,"the condition has length > 1")
for(x in list(NA_integer_,NA_real_,NA_complex_,NaN,NA_character_,"bad",list(TRUE)))
    check(x,"argument is not interpretable as logical")
check(NA,"missing value where TRUE/FALSE needed")
for(x in list(1i,1+0i,"True",as.raw(1L))) check(x,1L)
for(x in list(0i,"F",as.raw(0L))) check(x,0L)
n <- 0L
while ({n<-n+1L;if(n<3L) next; FALSE}) stop("wrong body")
stopifnot(n==3L)
do.call("while",list(quote({break;TRUE}),quote(stop("wrong body"))))
n <- 0L
repeat {
    n <- n+1L
    while ({break;FALSE}) stop("wrong body")
    if(n==2L) break
}
stopifnot(n==2L)
stopifnot(identical(tryCatch(for(i in new.env()) NULL,error=conditionMessage),
                    "invalid for() loop sequence"))
"#).unwrap();
}

#[test]
fn intermediate_context_unwinding_and_restart_continuations_match_gnu() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
# 1. Exiting frame remains active on the context stack during on.exit:
#    sys.nframe(), sys.call(), sys.frame(sys.nframe()), sys.function(), match.call(), parent.frame()
local({
    outer_env <- NULL
    inner_env <- NULL
    seen <- list()
    helper <- function() {
        list(
            p1 = identical(parent.frame(1L), inner_env),
            p2 = identical(parent.frame(2L), outer_env)
        )
    }
    inner <- function(a, b = 2L) {
        inner_env <<- environment()
        on.exit({
            seen$nframe <<- sys.nframe()
            seen$same_frame <<- identical(sys.frame(sys.nframe()), inner_env)
            seen$sys_call <<- deparse1(sys.call())
            seen$match_call <<- deparse1(match.call())
            seen$is_fn <<- is.function(sys.function())
            seen$parent_is_outer <<- identical(parent.frame(), outer_env)
            seen$helper <<- helper()
            seen$ret <<- returnValue("NONE")
        })
        return(a + b)
    }
    outer <- function() {
        outer_env <<- environment()
        on.exit({
            seen$outer_nframe <<- sys.nframe()
            seen$outer_call <<- deparse1(sys.call())
            seen$outer_ret <<- returnValue("NONE")
        })
        inner(10L)
    }
    res <- outer()
    stopifnot(
        identical(res, 12L),
        seen$same_frame,
        identical(seen$sys_call, "inner(10L)"),
        identical(seen$match_call, "inner(a = 10L)"),
        seen$is_fn,
        seen$parent_is_outer,
        seen$helper$p1,
        seen$helper$p2,
        identical(seen$ret, 12L),
        identical(seen$outer_call, "outer()"),
        identical(seen$outer_ret, 12L),
        identical(seen$nframe, seen$outer_nframe + 1L)
    )
})

# 2. conditionCall() when on.exit throws an error names the exiting function
local({
    f <- function() {
        on.exit(stop("from_onexit"))
        1L
    }
    e <- tryCatch(f(), error = identity)
    stopifnot(
        identical(conditionMessage(e), "from_onexit"),
        identical(deparse1(conditionCall(e)), "f()")
    )
})

# 3. Multi-frame restart unwind order, restart visibility, and return()/restart hijack
local({
    tr <- character()
    f3 <- function() {
        on.exit(tr <<- c(tr, paste0("f3:", deparse1(sys.call()), ":", !is.null(findRestart("r1")))))
        invokeRestart("r1", "done")
    }
    f2 <- function() {
        on.exit(tr <<- c(tr, paste0("f2:", deparse1(sys.call()), ":", !is.null(findRestart("r1")))))
        f3()
    }
    f1 <- function() {
        on.exit(tr <<- c(tr, paste0("f1:", deparse1(sys.call()), ":", !is.null(findRestart("r1")))))
        f2()
    }
    res <- withRestarts(f1(), r1 = function(x) { tr <<- c(tr, "handler_r1"); x })
    stopifnot(
        identical(res, "done"),
        identical(tr, c("f3:f3():TRUE", "f2:f2():TRUE", "f1:f1():TRUE", "handler_r1"))
    )

    # Intervening on.exit redirects restart via return() or to an outer restart
    hijack_ret <- function() {
        f <- function() {
            on.exit(return(777L))
            invokeRestart("r1", 99L)
        }
        withRestarts(f(), r1 = function(x) x + 1L)
    }
    hijack_outer <- function() {
        f <- function() {
            on.exit(invokeRestart("outer_r", 555L))
            invokeRestart("inner_r", 99L)
        }
        withRestarts(withRestarts(f(), inner_r = function(x) x + 1L), outer_r = function(x) x + 2L)
    }
    stopifnot(identical(hijack_ret(), 777L), identical(hijack_outer(), 557L))
})

# 4. Promise-forced non-local return across tryCatch(finally=...) & on.exit, plus GC during unwind
local({
    tr <- character()
    g <- function(x) {
        on.exit({
            invisible(gc())
            tr <<- c(tr, paste0("g:", returnValue("NONE")))
        })
        tryCatch(force(x), finally = { invisible(gc()); tr <<- c(tr, "finally") })
        "after_force"
    }
    outer <- function() {
        on.exit({
            invisible(gc())
            tr <<- c(tr, paste0("outer:", returnValue("NONE")))
        })
        g(return(paste0("non", "local")))
        "unreachable"
    }
    res <- outer()
    stopifnot(
        identical(res, "nonlocal"),
        identical(tr, c("finally", "g:NONE", "outer:nonlocal"))
    )
})

# 5. Nested on.exit registration inside on.exit is visible to sys.on.exit() but does not re-run
local({
    tr <- character()
    f <- function() {
        on.exit({
            tr <<- c(tr, "h1")
            on.exit(tr <<- c(tr, "should_not_run"), add = TRUE)
            tr <<- c(tr, deparse1(sys.on.exit()))
        }, add = TRUE)
        on.exit(tr <<- c(tr, "h2"), add = TRUE)
        1L
    }
    f()
    stopifnot(identical(tr, c("h1", "tr <<- c(tr, \"should_not_run\")", "h2")))
})

# 6. Compiled nested loops unwinding through on.exit + restart + error
local({
    f <- compiler::cmpfun(function(mode) {
        tr <- character()
        step <- function(i, j) {
            on.exit(tr <<- c(tr, paste0(i, ":", j)))
            if (i == 2L && j == 2L) {
                if (mode == "restart") invokeRestart("escape", i * 100L + j)
                if (mode == "error") stop("loop_boom")
            }
            i + j
        }
        out <- tryCatch(
            withRestarts({
                s <- 0L
                for (i in 1:3) {
                    for (j in 1:3) {
                        s <- s + step(i, j)
                    }
                }
                s
            }, escape = function(v) v),
            error = function(e) conditionMessage(e)
        )
        list(out = out, tr = tr)
    })
    r1 <- f("restart")
    r2 <- f("error")
    stopifnot(
        identical(r1$out, 202L),
        identical(r1$tr, c("1:1", "1:2", "1:3", "2:1", "2:2")),
        identical(r2$out, "loop_boom"),
        identical(r2$tr, c("1:1", "1:2", "1:3", "2:1", "2:2"))
    )
})

# 7. S3 UseMethod on.exit preserves method and generic sys.call() / sys.nframe()
local({
    tr <- list()
    mygen <- function(x) {
        on.exit(tr$gen <<- list(call = deparse1(sys.call()), n = sys.nframe()))
        UseMethod("mygen")
    }
    mygen.foo <- function(x) {
        on.exit(tr$meth <<- list(call = deparse1(sys.call()), n = sys.nframe()))
        x + 1L
    }
    res <- mygen(structure(5L, class = "foo"))
    stopifnot(
        identical(unclass(res), 6L),
        identical(tr$meth$call, "mygen.foo(structure(5L, class = \"foo\"))"),
        identical(tr$gen$call, "mygen(structure(5L, class = \"foo\"))"),
        identical(tr$meth$n, tr$gen$n + 1L)
    )
})
"##,
        )
        .unwrap();
}
