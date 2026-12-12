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
