#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn lowess_preserves_ties_and_validates_native_arguments() {
    Session::try_new().expect("initialize session")
        .eval_script(
            r#"x <- c(1,2,2,2,3,4,5)
y <- c(1,7,3,9,2,4,1)
direct <- .Call(stats:::C_lowess,x,y,2/3,3L,1)
fit <- lowess(x,y,delta=1)
stopifnot(identical(fit$x,x), identical(fit$y,direct), identical(direct[2],direct[4]),
          identical(lowess(3)$y,3),
          identical(lowess(list(x=x,y=y),delta=1), fit),
          identical(tryCatch(lowess(1:3,1:2),error=conditionMessage),"'x' and 'y' lengths differ"),
          identical(tryCatch(.Call(stats:::C_lowess,1:3,1:3,1,0,0),error=conditionMessage),"invalid input"),
          identical(tryCatch(lowess(1:3,f=0),error=conditionMessage),"'f' must be finite and > 0"),
          identical(tryCatch(lowess(1:3,iter=-1),error=conditionMessage),"'iter' must be finite and >= 0"),
          identical(tryCatch(lowess(1:3,delta=-1),error=conditionMessage),"'delta' must be finite and > 0"))
"#,
        )
        .unwrap();
}

#[test]
fn ksmooth_converts_points_and_preserves_their_names() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"x <- c(1L,2L,2L,3L,4L)
y <- c(2,3,4,2,6)
p <- c(a=1L,b=2L,c=3L,d=6L)
result <- .Call(stats:::C_ksmooth,x,y,p,1L,1)
stopifnot(identical(result,list(x=c(a=1,b=2,c=3,d=6),y=c(2,3.5,2,NA_real_))),
          identical(result,ksmooth(x,y,bandwidth=1,x.points=rev(p))))
z <- .Call(stats:::C_ksmooth,x,y,p,2L,2)
stopifnot(identical(z,ksmooth(x,y,"normal",2,x.points=p)),
          all(is.na(ksmooth(x,y,"normal",0,x.points=p)$y)),
          all(is.na(.Call(stats:::C_ksmooth,x,y,p,0L,2)$y)))
"#,
        )
        .unwrap();
}

#[test]
fn native_smoothers_check_lengths_before_indexing() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
z <- .Call(stats:::C_ksmooth, numeric(), numeric(), 1:2, 1L, 1)
stopifnot(identical(z,list(x=c(1,2), y=c(NA_real_,NA_real_))),
          identical(.Call(stats:::C_ksmooth, 1, 2, numeric(), 1L, 1),
                    list(x=numeric(),y=numeric())),
          identical(tryCatch(.Call(stats:::C_lowess,c(1,2),3,1,1L,0),error=conditionMessage),
                    "invalid input"),
          identical(tryCatch(.Call(stats:::C_ksmooth,1:2,1,2,1L,1),error=conditionMessage),
                    "invalid input"))
"#,
        )
        .unwrap();
}

#[test]
fn smoother_workspaces_respect_the_session_cap() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script("x <- rep(1,65536L); invisible(gc())")
        .unwrap();
    for expr in [
        ".Call(stats:::C_lowess,x,x,0.5,1L,0)",
        ".Call(stats:::C_ksmooth,1,1,1:200000,1L,0.5)",
    ] {
        session.heap.limits.memory_cap_bytes = Some(session.heap.payload_bytes() + 512 * 1024);
        let err = session.eval_script(expr).unwrap_err();
        assert!(err.to_string().contains("memory limit exceeded"), "{err}");
        assert!(!session.heap.limits.memory_cap_tripped);
        session.heap.limits.memory_cap_bytes = None;
    }
    session
        .eval_script("invisible(gc()); stopifnot(identical(lowess(2)$y,2))")
        .unwrap();
}
