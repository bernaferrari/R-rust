#![forbid(unsafe_code)]

use r_base::session::Session;
use std::sync::{Arc, atomic::AtomicBool};

#[test]
fn nonfinite_factors_skip_condition_estimation_for_real_and_complex_systems() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
a <- matrix(NaN, 3, 3, dimnames=list(one=1:3, two=letters[1:3]))
b <- cbind(1:3, NA)
dimnames(b) <- list(One=4:6, Two=11:12)
for (x in list(a, a+0i)) {
    z <- solve(x,b)
    v <- solve(x, 1:3)
    stopifnot(all(is.na(z)), all(is.na(v)), identical(names(v),letters[1:3]),
              identical(dimnames(z),list(letters[1:3],c("11","12"))),
              identical(is.complex(x), is.complex(z)))
}
stopifnot(identical(solve(matrix(Inf),1),0))
"#,
        )
        .unwrap();
}

#[test]
fn solve_pivots_complex_rhs_and_validates_shape_before_factoring() {
    Session::try_new().expect("initialize session").eval_script(r#"
a <- matrix(c(0,3+1i,2+1i,4-3i),2)
z <- c(3-5i,1i)
b <- cbind(z,z)
for (x in list(a, Re(a))) {
    stopifnot(max(Mod(x %*% solve(x,b) - b)) < 1e-12,
              max(Mod(x %*% solve(x) - diag(2))) < 1e-12)
}
colnames(a) <- c("A","B")
stopifnot(is.null(dimnames(solve(a))), identical(names(solve(a,1:2)),colnames(a)))
msg <- function(x) tryCatch({force(x); "unexpected success"},error=conditionMessage)
stopifnot(identical(msg(solve(matrix(numeric(),0,0))), "'a' is 0-diml"),
          identical(msg(solve(1:2)), "'a' (2 x 1) must be square"),
          identical(msg(solve(matrix(0,2,2),1)), "'b' (1 x 1) must be compatible with 'a' (2 x 2)"),
          identical(msg(solve(a,matrix(numeric(),2,0))), "no right-hand side in 'b'"),
          identical(msg(solve(matrix(0i,2,2))), "Lapack routine zgesv: system is exactly singular: U[1,1] = 0"),
          identical(msg(solve(diag(c(1,1e-20))+0i)),
                    "system is computationally singular: reciprocal condition number = 1e-20"),
          identical(solve(2,4),2))
"#).unwrap();
}

#[test]
fn solve_admits_simultaneous_workspace_and_recovers_after_cancellation() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script("a <- diag(256L); z <- a+0i; invisible(gc())")
        .unwrap();
    // A single dense copy fits, but the factor and inverse together do not.
    for (call, bytes) in [("solve(a)", 768 * 1024), ("solve(z)", 1536 * 1024)] {
        session.heap.limits.memory_cap_bytes = Some(session.heap.payload_bytes() + bytes);
        let error = session.eval_script(call).unwrap_err();
        assert!(
            error.to_string().contains("memory limit exceeded"),
            "{error}"
        );
        assert!(!session.heap.limits.memory_cap_tripped);
        session.heap.limits.memory_cap_bytes = None;
    }
    session.heap.limits.cancellation = Some(Arc::new(AtomicBool::new(true)));
    let error = session.eval_script("solve(z)").unwrap_err();
    assert!(error.to_string().contains("operation cancelled"), "{error}");
    session.heap.limits.cancellation = None;
    session
        .eval_script("stopifnot(identical(solve(2,4),2))")
        .unwrap();
}

#[test]
fn solve_checks_compact_lengths_before_materialization() {
    let mut session = Session::try_new().expect("initialize session");
    session.heap.limits.memory_cap_bytes = Some(session.heap.payload_bytes() + 1024 * 1024);
    session.eval_script(r#"
## GNU serialize(10000000:1, NULL, ascii=TRUE) represents the sequence compactly.
desc <- charToRaw("A\n3\n263936\n197888\n5\nUTF-8\n238\n2\n1\n262153\n14\ncompact_intseq\n2\n1\n262153\n4\nbase\n2\n13\n1\n13\n254\n14\n3\n10000000\n10000000\n-1\n254\n")
msg <- function(x) tryCatch({force(x); "unexpected success"},error=conditionMessage)
stopifnot(identical(msg(solve.default(unserialize(desc))), "'a' (10000000 x 1) must be square"),
          identical(msg(solve.default(1,unserialize(desc))), "'b' (10000000 x 1) must be compatible with 'a' (1 x 1)"))
"#).unwrap();
}
