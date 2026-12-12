#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn scalar_array_writes_reuse_detached_storage_and_preserve_aliases() {
    Session::new()
        .eval_script(
            r#"
m <- matrix(1:4, 2)
eval(compiler::compile(quote(m[1,1])))
stopifnot(max(.Internal(named(m)), .Internal(refcnt(m))) == 1)

ma <- .Internal(address(m))
eval(compiler::compile(quote(m[1,1] <- 2L)))
stopifnot(identical(.Internal(address(m)), ma))

a <- array(1:8, rep(2, 3))
eval(compiler::compile(quote(a[1,1,1])))
stopifnot(max(.Internal(named(a)), .Internal(refcnt(a))) == 1)

aa <- .Internal(address(a))
eval(compiler::compile(quote(a[1,1,1] <- 2L)))
stopifnot(identical(.Internal(address(a)), aa))
m <- matrix(1:4,2)
ma <- .Internal(address(m))
alias <- m
eval(compiler::compile(quote(m[1,1]<-7L)))
stopifnot(identical(alias, matrix(1:4, 2)), identical(m[1,1], 7L),
          !identical(.Internal(address(m)),ma))
m <- matrix(1:4,2)
ma <- .Internal(address(m))
box <- list(list(m))
m[1,2] <- 9L
stopifnot(identical(box[[1]][[1]],matrix(1:4,2)),
          !identical(.Internal(address(m)),ma))
m <- matrix(1:4,2)
m[{saved <- m; 1}, 1] <- 9L
stopifnot(identical(saved,matrix(1:4,2)))
m <- matrix(1:4,2)
z <- m + (m[1,1] <- 2L)
stopifnot(identical(z[1,1], 3L))
 "#,
        )
        .unwrap();
}
