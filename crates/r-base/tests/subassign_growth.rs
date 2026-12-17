#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn sparse_replacement_rejects_growth_before_padding() {
    let mut session = Session::new();
    session.heap.limits.memory_cap_bytes = Some(session.heap.payload_bytes() + 512 * 1024);
    for code in [
        "x <- list(1L); x[[1000000]] <- 2L",
        "x <- NULL; x[[1000000]] <- list(2L)",
        "x <- pairlist(a=1L); x[[1000000]] <- 2L",
        "x <- 1L; x[[1000000]] <- 2L",
        "x <- c(a='x'); x[1000000] <- 'y'",
        "x <- expression(a); x[1000000] <- expression(b)",
        "x <- expression(a); x[[1000000]] <- quote(b)",
    ] {
        let err = session.eval_script(code).unwrap_err();
        assert!(
            err.to_string().contains("memory limit exceeded"),
            "{code}: {err}"
        );
    }
}

#[test]
fn sparse_replacement_preserves_existing_tail_and_pads_new_names() {
    Session::new()
        .eval_script(
            r#"
x <- list(a=1L,b=2L)
x[[4L]] <- 9L
stopifnot(identical(x,structure(list(1L,2L,NULL,9L), names=c("a","b","",""))))
x[[1L]] <- 8L
stopifnot(identical(x[[4L]],9L))
x[[10L]] <- NULL
stopifnot(length(x)==4L)
x <- c(a=1L,b=2L)
x[4L] <- 4L
x[1L] <- 5L
stopifnot(identical(x,structure(c(5L,2L,NA_integer_,4L), names=c("a","b","",""))))
"#,
        )
        .unwrap();
}

#[test]
fn expression_double_bracket_subassign_matches_gnu() {
    Session::new()
        .eval_script(
            r#"
options(warn = 2)
e <- expression(a = pi, b = pi^2)

e1 <- e
e1[["b"]] <- quote(pi^3)
stopifnot(is.expression(e1), identical(names(e1), c("a", "b")), identical(e1[[2]], quote(pi^3)))

e2 <- e
e2[["a"]] <- NULL
stopifnot(is.expression(e2), identical(names(e2), "b"), identical(e2[[1]], quote(pi^2)))

e3 <- e
e3[["c"]] <- quote(f())
stopifnot(is.expression(e3), identical(names(e3), c("a", "b", "c")), identical(e3[[3]], quote(f())))

e4 <- e
e4[["a"]] <- 1:3
stopifnot(is.expression(e4), identical(e4[[1]], 1:3))

e5 <- e
e5[["a"]] <- expression(u, v)
stopifnot(is.expression(e5), is.expression(e5[[1]]), length(e5[[1]]) == 2L)

e6 <- e
e6[[5L]] <- quote(x + 1)
stopifnot(
  is.expression(e6),
  length(e6) == 5L,
  identical(names(e6), c("a", "b", "", "", "")),
  is.null(e6[[3]]),
  is.null(e6[[4]]),
  identical(e6[[5]], quote(x + 1))
)

e7 <- e
e7[[c(2L, 2L)]] <- quote(z)
stopifnot(is.expression(e7), identical(e7[[2]], quote(z^2)))

e8 <- expression(a = pi)
e8[["a"]] <- NULL
stopifnot(is.expression(e8), length(e8) == 0L, identical(names(e8), character(0)))

e9 <- e
e9[[5L]] <- NULL
stopifnot(identical(e9, e))

e10 <- e
e10[["z"]] <- NULL
stopifnot(identical(e10, e))

e11 <- structure(expression(a = pi, b = pi^2), foo = "bar")
e11[["b"]] <- quote(x)
stopifnot(is.expression(e11), identical(attr(e11, "foo"), "bar"), identical(e11[[2]], quote(x)))
"#,
        )
        .unwrap();
}
