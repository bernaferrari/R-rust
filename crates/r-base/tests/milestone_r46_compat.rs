use r_base::session::Session;

fn eval_ok(session: &mut Session, code: &str) {
    let mut out = Vec::new();
    let mut err = Vec::new();
    let ok = session
        .eval_to_streams(code, &mut out, &mut err)
        .expect("eval_to_streams io error");
    assert!(
        ok,
        "eval failed for:\n{code}\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out),
        String::from_utf8_lossy(&err)
    );
}

#[test]
fn binding_and_dot_introspection_internals() {
    let mut session = Session::new();
    eval_ok(
        &mut session,
        r#"
        getBindingType <- function(sym, env = parent.frame()) {
            if (is.character(sym)) sym <- as.name(sym)
            .Internal(getBindingType(sym, env))
        }
        delayedExpr <- function(sym, env = parent.frame()) {
            if (is.character(sym)) sym <- as.name(sym)
            .Internal(delayedBindingExpression(sym, env))
        }
        delayedEnv <- function(sym, env = parent.frame()) {
            if (is.character(sym)) sym <- as.name(sym)
            .Internal(delayedBindingEnvironment(sym, env))
        }
        forcedExpr <- function(sym, env = parent.frame()) {
            if (is.character(sym)) sym <- as.name(sym)
            .Internal(forcedBindingExpression(sym, env))
        }
        stopifnot(
            (function() getBindingType("x"))() == "unbound",
            (function() { x <- 1; getBindingType("x") })() == "value",
            (function(x) getBindingType("x"))() == "missing",
            (function(x) getBindingType("x"))(1) == "delayed",
            (function(x) { x; getBindingType("x") })(1) == "forced",
            (function() { makeActiveBinding("x", function(v) 1, environment()); getBindingType("x") })() == "active"
        )
        # Promise chains through `...` forwarding
        e <- environment()
        x <- 1
        g <- function(x) getBindingType("x")
        f1 <- function(...) g(...)
        f2 <- function(...) { force(..1); g(...) }
        stopifnot(f1(x) == "delayed", f2(x) == "forced")

        get_expr <- function(x) delayedExpr("x")
        get_env <- function(x) delayedEnv("x")
        mid_expr <- function(...) get_expr(...)
        mid_env <- function(...) get_env(...)
        stopifnot(
            identical((function(...) mid_expr(...))(x), quote(x)),
            identical((function(...) mid_env(...))(x), e)
        )
        inner_forced <- function(x) forcedExpr("x")
        stopifnot(identical((function(...) { force(..1); inner_forced(...) })(x), quote(x)))

        # Dot introspection + non-DOTSXP skipping + inherits = FALSE
        getDotType <- function(i, env = parent.frame(), inherits = TRUE)
            .Internal(getDotType(i, env, inherits))
        dotsExist <- function(env = parent.frame(), inherits = TRUE)
            .Internal(dotsExist(env, inherits))
        dotsLength <- function(env = parent.frame(), inherits = TRUE)
            .Internal(dotsLength(env, inherits))
        dotsNames <- function(env = parent.frame(), inherits = TRUE)
            .Internal(dotsNames(env, inherits))
        dotsElt <- function(i, env = parent.frame(), inherits = TRUE)
            .Internal(dotsElt(i, env, inherits))

        stopifnot(
            (function(...) getDotType(1L, environment()))(x) == "delayed",
            (function(...) getDotType(1L, environment()))(, 1) == "missing",
            (function(...) { force(..1); getDotType(1L, environment()) })(x) == "forced",
            isTRUE((function(...) dotsExist())()),
            isFALSE((function() dotsExist())()),
            isFALSE((function(...) local(dotsExist(inherits = FALSE)))(1)),
            (function(...) dotsLength(inherits = FALSE))(1, 2, 3) == 3L,
            identical((function(...) dotsNames(inherits = FALSE))(a = 1, b = 2), c("a", "b")),
            (function(...) dotsElt(2L, inherits = FALSE))(10, 20) == 20,
            grepl("no ... to look in", tryCatch((function(...) { "..." <- 1; ...elt(1) })(1), error = conditionMessage)),
            grepl("incorrect context", tryCatch((function(...) { "..." <- NULL; ...names() })(a = 1), error = conditionMessage))
        )
        # Missing dot element signals missingArgError
        stopifnot(inherits(tryCatch((function(...) ...elt(1))(, 1), error = identity), "missingArgError"))
        "#,
    );
}

#[test]
fn tailcall_frame_jump_and_promise_forwarding() {
    let mut session = Session::new();
    eval_ok(
        &mut session,
        r#"
        stopifnot(identical((function() 1 + Tailcall(log, 1))(), 0))
        f <- function(x) {
            e <- environment()
            g <- function() evalq(Tailcall(identity, x), e)
            g()
            "B"
        }
        stopifnot(identical(f("A"), "A"))
        f_sub <- function(x) Tailcall(function(y) substitute(y), x)
        stopifnot(identical(f_sub(1 + 2), quote(1 + 2)))
        g_def <- function(x) Tailcall(function(y = 1) y, x)
        stopifnot(identical(g_def(), 1))
        f_pf <- function() Tailcall(function() parent.frame())
        stopifnot(identical(f_pf(), environment()))
        "#,
    );
}

#[test]
fn r46_base_corner_fixes() {
    let mut session = Session::new();
    eval_ok(
        &mut session,
        r#"
        # 1D array character subassignment preserves dim and dimnames
        x <- array(1:3, dim = 3L, dimnames = list(c("a", "b", "c")))
        x["a"] <- 100
        stopifnot(identical(dim(x), 3L), identical(dimnames(x), list(c("a", "b", "c"))), x[["a"]] == 100)

        # array(, NULL) errors with 'dim' cannot be of length 0
        stopifnot(grepl("length 0", tryCatch(array(, NULL), error = conditionMessage)))

        # trig_unary arity error wording (PR#19065)
        stopifnot(grepl("0 arguments passed to 'sin' which requires 1", tryCatch(sin(), error = conditionMessage)))

        # environment(primitive) <- env deprecates without crashing
        warned <- FALSE
        res <- withCallingHandlers(
            { environment(sum) <- new.env(); TRUE },
            warning = function(w) { warned <<- grepl("deprecated", conditionMessage(w)); invokeRestart("muffleWarning") }
        )
        stopifnot(isTRUE(res), isTRUE(warned))

        # .OBJSXP() + mode = "object" + deparse
        o <- .OBJSXP()
        stopifnot(
            typeof(o) == "object",
            identical(deparse(o), ".OBJSXP()"),
            exists("o", mode = "object", inherits = FALSE),
            !exists("o", mode = "S4", inherits = FALSE)
        )

        # cbind/rbind S3 deparse.level forwarding preserves exact numeric/integer type (PR#18579)
        cbind.dltest <- function(..., deparse.level = 1) deparse.level
        x_dl <- structure(1, class = "dltest")
        stopifnot(
            identical(cbind(x_dl, deparse.level = 0), 0),
            identical(cbind(x_dl, deparse.level = 2L), 2L)
        )

        # Array extraction subscriptOutOfBoundsError populates $subscript
        cond <- tryCatch(matrix(1:6, nrow = 2)[3, 1], subscriptOutOfBoundsError = identity)
        stopifnot(inherits(cond, "subscriptOutOfBoundsError"), identical(cond$subscript, 1L))

        # .enc2utf8_sub
        stopifnot(
            identical(.enc2utf8_sub("hello"), "hello"),
            identical(.enc2utf8_sub(1:3), 1:3)
        )
        "#,
    );
}
