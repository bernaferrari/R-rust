#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn recursive_index_parents() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
x <- list(a=1:3, b=2:4)
before <- x
msg <- tryCatch({x[[c("c", "d")]] <- NA}, error=conditionMessage)
stopifnot(identical(msg, "no such index at level 1\n"), identical(x, before))
x <- list()
stopifnot(identical(tryCatch({x[[2:3]] <- 1}, error=conditionMessage), msg),
          identical(x, list()))
x <- list(a=list(), b=1L)
before <- x
msg2 <- tryCatch({x[[c("a", "c", "d")]] <- 7L}, error=conditionMessage)
msg3 <- tryCatch({x[[c(2, 1, 1)]] <- 7L}, error=conditionMessage)
stopifnot(identical(msg2, "no such index at level 2\n"),
          identical(msg3, "recursive indexing failed at level 2\n"), identical(x, before))
x[[c("a","z")]] <- 7L
stopifnot(identical(x, list(a=list(z=7L), b=1L)), identical(before, list(a=list(), b=1L)))
x <- list()
err <- tryCatch({x[[2:3]] <- 1}, error=identity)
stopifnot(identical(conditionCall(err)[[1L]], as.name("[[<-")),
          identical(conditionCall(err)[[2L]], as.name("*tmp*")))
"#,
        )
        .unwrap();
}
