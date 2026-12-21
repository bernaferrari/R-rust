#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn arma_uses_registered_recursion_and_accepts_empty_coefficients() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"ar <- c(.75, -.125)
ma <- c(1, .5)
expected <- c(1.75,1.6875,1.046875,.57421875,.2998046875,.153076171875)
stopifnot(identical(.Call(stats:::C_ARMAtoMA,ar,ma,6L),expected),
          identical(ARMAtoMA(ar,ma,lag.max=6),expected),
          identical(ARMAtoMA(lag.max=3),numeric(3)),
          identical(.Call(stats:::C_ARMAtoMA,numeric(),ma,2:4),ma),
          identical(.Call(stats:::C_ARMAtoMA,numeric(),ma,"2"),ma))
for (n in list(0, -1, NA_integer_, numeric())) {
  msg <- tryCatch(ARMAtoMA(ar,ma,n), error=conditionMessage)
  stopifnot(identical(msg,"invalid value of lag.max"))
}
"#,
        )
        .unwrap();
}

#[test]
fn isotonic_knots_and_original_observation_order() {
    Session::try_new().expect("initialize session").eval_script(r#"y <- c(a=3,b=4,c=5,d=3,e=4,f=5)
ans <- .Call(stats:::C_isoreg,y)
stopifnot(identical(ans, list(y=y,yc=c(0,3,7,12,15,19,24),yf=c(3,4,4,4,4,5),iKnots=c(1L,2L,4L,5L,6L))))
emp <- .Call(stats:::C_isoreg, numeric())
stopifnot(length(emp$yc)==1L,identical(emp$yf,numeric()),identical(emp$iKnots,integer()))
z <- isoreg(c(3,1,2,1,2), c(0,1,3,4,7))
stopifnot(identical(names(z),c("x","y","yf","yc","iKnots","isOrd","ord","call")),
          identical(z$ord,c(4L,2L,5L,3L,1L)), !z$isOrd,
          identical(z$yc,c(0,4,5,12,15,15)), identical(z$iKnots,c(2L,5L)),
          identical(fitted(z),c(10/3,2.5,10/3,2.5,10/3)),
          identical(residuals(z),z$y - fitted(z)),
          identical(tryCatch(isoreg(c(1,NA)), error=conditionMessage), "missing values not allowed"),
          identical(tryCatch(isoreg(c(1,Inf)), error=conditionMessage), "non-finite sum(y) == inf is not allowed"))
"#).unwrap();
}

#[test]
fn tree_labels_follow_first_leaf_order_and_support_duplicate_cuts() {
    Session::try_new().expect("initialize session").eval_script(r#"tree <- list(merge=matrix(c(-3,-1,1,-4,-2,2),3), labels=letters[1:4],height=c(.5,1,2))
r <- .Call(stats:::C_cutree,tree$merge,c(1L,2L,3L,4L,2L))
expected <- cbind(rep(1L,4),c(1L,1L,2L,2L),c(1L,2L,3L,3L),1:4,c(1L,1L,2L,2L))
stopifnot(identical(r,expected),
          identical(cutree(tree,k=3L),c(a=1L,b=2L,c=3L,d=3L)),
          identical(unname(cutree(tree,h=c(-1,.5,1.5,2))),r[,4:1]),
          identical(dim(.Call(stats:::C_cutree,tree$merge,integer())), c(4L,0L)))
"#).unwrap();
}

#[test]
fn malformed_merge_references_are_rejected_without_mutation() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
for (x in list(c(-1L,-1L), c(-2L,0L), c(1L,-2L), c(NA_integer_,-1L),
               c(-3L,-1L), c(-4L,-1L))) {
    m <- matrix(x,1,2)
    msg <- tryCatch(.Call(stats:::C_cutree, m, 1L), error=conditionMessage)
    stopifnot(identical(msg,"invalid 'tree' ('merge' component)"), identical(as.vector(m),x))
}
"#,
        )
        .unwrap();
}

#[test]
fn admission_precedes_large_native_workspaces() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            "y <- rep(1,32768); m <- matrix(c(-1L,-2L),1,2); k <- rep(1L,100000); invisible(gc())",
        )
        .unwrap();
    for expr in [
        ".Call(stats:::C_ARMAtoMA, 0.5, numeric(), 200000L)",
        ".Call(stats:::C_isoreg, y)",
        ".Call(stats:::C_cutree, m, k)",
    ] {
        session.heap.limits.memory_cap_bytes = Some(session.heap.payload_bytes() + 512 * 1024);
        let err = session.eval_script(expr).unwrap_err();
        assert!(err.to_string().contains("memory limit exceeded"), "{err}");
        assert!(!session.heap.limits.memory_cap_tripped);
        session.heap.limits.memory_cap_bytes = None;
    }
    session
        .eval_script("invisible(gc()); stopifnot(identical(ARMAtoMA(.5, lag.max=2),c(.5,.25)))")
        .unwrap();
}
