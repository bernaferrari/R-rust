#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn scalar_array_writes_reuse_detached_storage_and_preserve_aliases() {
    Session::try_new()
        .expect("initialize session")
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

#[test]
fn numeric_writes_preserve_private_identity_and_detach_aliases() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
x <- numeric(5)
a <- .Internal(address(x))
stopifnot(typeof(a)=="externalptr",identical(a,.Internal(address(x))))
x[2L] <- 3
b <- .Internal(address(x))
x[[3L]] <- 4
stopifnot(identical(a,b), identical(b,.Internal(address(x))))
alias <- x
x[[3L]] <- 8
stopifnot(!identical(b,.Internal(address(x))), identical(alias,c(0,3,4,0,0)))
x <- c(1,2)
x[{z <- x;1L}] <- 4
stopifnot(identical(z,c(1,2)))
x <- c(1,2)
stopifnot(identical(c(x, {x[1L] <- 9; x}),c(1,2,9,2)))
x <- c(1L,2L)
a <- .Internal(address(x))
x[[1L]] <- 9L
stopifnot(identical(a,.Internal(address(x))))
x[3L] <- 2L
stopifnot(!identical(a,.Internal(address(x))))
"#,
        )
        .unwrap();
}

#[test]
fn scalar_writes_keep_nested_references_locks_and_custom_setters() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
x <- c(1,2,3)
alias <- list(list(x))
x[2L] <- 4
stopifnot(identical(alias[[1]][[1]], c(1,2,3)))
x <- c(1,2,3)
f <- local({saved <- x; function() saved})
x[[1]] <- 5
stopifnot(identical(f(),c(1,2,3)))
x <- c(1,2,3)
x[1] <- { y <- x; 11 }
stopifnot(identical(y,c(1,2,3)))
x <- c(1,2,3)
before <- x
lockBinding("x",.GlobalEnv)
stopifnot(inherits(try(x[2L] <- 99,silent=TRUE),"try-error"))
unlockBinding("x",.GlobalEnv)
stopifnot(identical(x,before))
x <- c(1,2,3)
called <- FALSE
`[<-` <- function(x,i,value){called <<- TRUE; 5}
x[1] <- 7
rm(`[<-`)
stopifnot(called,identical(x,5))
x <- 1:2
x[2] <- 4.5
stopifnot(identical(x, c(1,4.5)))
x <- c(5,6)
stopifnot(identical((x[[1]] <- 4),4), identical(x,c(4,6)))
x <- c(1,2)
x[-1] <- 4
stopifnot(identical(x,c(1,4)))
x <- c(1,2)
x[1.5] <- 8
stopifnot(identical(x,c(8,2)))
x <- c(1,2)
x[[2]] <- x[1]
stopifnot(identical(x,c(1,1)))
"#,
        )
        .unwrap();
}

#[test]
fn whole_columns_match_explicit_rows_including_labels_and_drop() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
labels <- list(rows = c("u","v","w"), cols = c("a","b","c"))
for (v in list(c(1, NA_real_, NaN, -Inf, -0, Inf, 7, 8, 9),
               c(1:8, NA_integer_), rep(c(TRUE, FALSE, NA), 3))) {
    m <- matrix(v, 3, dimnames = labels)
    for (p in list(c(3L,1L,3L), "b", c("c","a"), -2L, integer(), c(NA_integer_,1L))) {
        stopifnot(identical(m[,p], m[1:3,p]),
                  identical(m[,p,drop=FALSE], m[1:3,p,drop=FALSE]))
    }
    copy <- m[,c(1L,1L)]
    copy[1,1] <- 0
    stopifnot(identical(m, matrix(v, 3, dimnames = labels)))
}
empty <- matrix(numeric(), 0, 3)
stopifnot(identical(empty[,c(2L,1L)], empty[integer(),c(2L,1L)]))
"#,
        )
        .unwrap();
}
