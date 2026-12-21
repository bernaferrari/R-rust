#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn base_registration_order_arity_and_forced_symbol_dispatch() {
    Session::try_new().expect("initialize session").eval_script(r#"
r <- getDLLRegisteredRoutines("base")
stopifnot(identical(names(r$.Call), c("R_addTaskCallback","R_getTaskCallbackNames","R_removeTaskCallback")),
          identical(names(r$.Fortran), c("dqrcf","dqrdc2","dqrqty","dqrqy","dqrrsd","dqrxb","dtrco")),
          identical(unname(vapply(r$.Call, function(x) x$numParameters, integer(1))), c(4L,0L,1L)),
          identical(unname(vapply(r$.Fortran, function(x) x$numParameters, integer(1))), c(8L,9L,7L,7L,7L,7L,6L)))
msg <- function(x) tryCatch({force(x); "unexpected success"}, error=conditionMessage)
n <- 0L
bad <- .C_R_addTaskCallback
bad$numParameters <- 1L
stopifnot(identical(msg(.Call(bad, {n <<- n+1L; identity})),
                    "Incorrect number of arguments (1), expecting 4 for 'R_addTaskCallback'"),
          n==1L, !length(getTaskCallbackNames()),
          identical(msg(.Call(.F_dqrcf,1L)), "NULL value passed as symbol address"),
          identical(msg(.Fortran(.C_R_getTaskCallbackNames)), "NULL value passed as symbol address"),
          identical(msg(.Call("R_getTaskCallbackNames",PACKAGE="base")),
                    '"R_getTaskCallbackNames" not available for .Call() for package "base"'),
          identical(msg(.Fortran("dqrcf",PACKAGE="base")),
                    '"dqrcf" not available for .Fortran() for package "base"'))
"#).unwrap();
}

#[test]
fn task_callbacks_alias_public_handlers_and_release_on_false() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
seen <- 0L
f <- function(expr, value, ok, visible, data) {
    seen <<- seen + data
    seen < 10L
}
id <- .Call(.C_R_addTaskCallback$address, f, 5L, TRUE, "live")
stopifnot(seen == 5L, identical(id,c(live=0L)), identical(getTaskCallbackNames(),"live"))
stopifnot(seen == 10L, !length(.Call(.C_R_getTaskCallbackNames)))
{
    handler <- function(...) TRUE
    id <- addTaskCallback(handler)
    stopifnot(identical(unname(id),1L), identical(names(id),"1"),
              .Call(.C_R_removeTaskCallback, "1"),
              !removeTaskCallback("1"),
              identical(names(addTaskCallback(handler)), "1"), removeTaskCallback(1L))
}
"#,
        )
        .unwrap();
}

#[test]
fn qr_registered_jobs_copy_back_factors_scores_and_singular_info() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
x <- matrix(c(1,1,1,1, 2,2,2,2, 0,1,2,3), 4L)
y <- matrix(c(2,3,5,7, 1,3,0,9), 4L)
q <- .Fortran(.F_dqrdc2, qr=x, 4L, 4L, 3L, 1e-7, rank=0L, aux=double(3),
              pivot=1:3, work={gc(); double(6)})
stopifnot(q$rank==2L, identical(q$pivot,c(1L,3L,2L)), identical(dim(q$qr),dim(x)),
          x[1L,1L]==1, q$qr[1L,1L]==-2, q$work[6L]==4)
apply_q <- function(s,v) .Fortran(s, q$qr, 4L, q$rank, q$aux, y=v, 2L, result=v)
t <- apply_q(.F_dqrqty,y)
b <- apply_q(.F_dqrqy,t$result)
e <- apply_q(.F_dqrrsd,y)
f <- apply_q(.F_dqrxb,y)
a <- .Fortran(.F_dqrcf$address, q$qr, 4L, q$rank, q$aux, y=y, 2L,
              coef=matrix(0,2L,2L), info=99L, NAOK=TRUE)
stopifnot(max(abs(b$result-y))<1e-12, identical(t$y,y), identical(a$y,t$result),
          identical(e$y,t$result), identical(f$y,t$result), max(abs(e$result+f$result-y))<1e-12,
          a$info==0L, max(abs(a$coef-c(1.7,1.7,0.1,2.1)))<1e-12)
singular <- .Fortran(.F_dqrcf, c(1,0,2,0), 2L, 2L, c(0,0), c(3,5), 1L, coef=double(2), info=0L)
empty <- .Fortran(.F_dqrcf, 3, 1L, 1L, 0, double(), 0L, double(), info=88L)
pad <- .Fortran(.F_dqrdc2, c(1,2,42,3,4,52),3L,2L,2L,1e-7,0L,double(2),1:2,double(4))
stopifnot(singular$info==2L, identical(singular$coef,c(3,5)), empty$info==88L,
          identical(pad[[1L]][c(3L,6L)], c(42,52)))
"#,
        )
        .unwrap();
}

#[test]
fn qr_rejects_short_or_mistyped_buffers_before_kernel_entry() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
fails <- function(expr) inherits(try(expr, silent=TRUE), "try-error")
stopifnot(fails(.Fortran(.F_dqrdc2,1,1L,1L,1L,1e-7,0L,0,1L,0)),
          fails(.Fortran(.F_dqrdc2,1,1L,2L,1L,1e-7,0L,0,1L,double(2))),
          fails(.Fortran(.F_dqrdc2,1,1L,1L,1L,1e-7,0L,0,1, double(2))),
          fails(.Fortran(.F_dqrcf, 1,1L,1L,0,1,1L,0,integer())),
          fails(.Fortran(.F_dqrqy,1,1L,1L,0,1,2147483647L,0)),
          fails(.Fortran(.F_dqrqty,1,1L,2L,0,1,1L,0)),
          fails(.Fortran(.F_dqrxb,1,1L,1L,0,1,1L,double())),
          fails(.Fortran(.F_dqrrsd,1,1L,1L,0,1,1L,0L)))
"#,
        )
        .unwrap();
}

#[test]
fn task_callbacks_see_the_expression_after_boundary_collection() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r#"
        id <- addTaskCallback(function(expr, value, ok, visible) {
            if (visible) cat(deparse(expr), "=", value, "\n")
            TRUE
        })
    "#,
        )
        .unwrap();

    session.heap.arena.gc_requested = true;
    let expected = "[1] 42\n40 + 2 = 42 \n";
    assert_eq!(session.eval_script("40 + 2").unwrap(), expected);
    session.heap.arena.gc_requested = true;
    assert_eq!(session.eval_full("40 + 2").stdout, expected);
    session.heap.arena.gc_requested = true;
    let stream = session.eval_full_bytes(b"40 + 2\ninvisible(readLines(n=1))\ninput\n");
    assert_eq!(stream.error, None);
    assert_eq!(stream.stdout, expected);
}
