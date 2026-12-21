#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn registered_multinomial_uses_scalar_counts_and_preserves_probability_names() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"set.seed(48)
p <- c(red=1L,green=0L,blue=3L)
z <- .Call(stats:::C_rmultinom,c(4L,2L),c(10L,0L),p)
after <- .Random.seed
stopifnot(identical(as.vector(z),c(3L,0L,7L,0L,0L,10L,0L,0L,10L,2L,0L,8L)),
          identical(dim(z),c(3L,4L)),identical(dimnames(z),list(names(p),NULL)),after[2]==4L)
set.seed(48)
stopifnot(identical(rmultinom(c(4L,2L),c(10L,0L),p),z),identical(.Random.seed,after),
          identical(dim(rmultinom(0L,5,p)),c(3L,0L)), all(rmultinom(2L,0L,p)==0L))
msg <- function(...) tryCatch(.Call(stats:::C_rmultinom,...),error=conditionMessage)
stopifnot(identical(msg(-1L,1,p),"invalid first argument 'n'"),
          identical(msg(1L,-1,p),"invalid second argument 'size'"),
          identical(msg(1L,1L,c(-1,NA)),"negative probability"),
          identical(msg(1L,1L,c(NA,-1)),"NA in probability vector"),
          identical(msg(1L,1L,c(0,0)),"no positive probabilities"),
          identical(.Random.seed,after))
p <- array(c(1,2,3),dim=3L,dimnames=list(c("a","b","c")))
stopifnot(identical(rownames(rmultinom(1L,3L,p)),names(p)))
"#,
        )
        .unwrap();
}

#[test]
fn multinomial_admission_precedes_random_draws() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script("set.seed(21); before <- .Random.seed")
        .unwrap();
    for expr in [
        ".Call(stats:::C_rmultinom,1000000L,3L,c(1,2))",
        ".Call(stats:::C_rmultinom,1L,3L,1:1000000)",
    ] {
        session.heap.limits.memory_cap_bytes = Some(session.heap.payload_bytes() + 512 * 1024);
        let err = session.eval_script(expr).unwrap_err();
        assert!(err.to_string().contains("memory limit exceeded"), "{err}");
        assert!(!session.heap.limits.memory_cap_tripped);
        session.heap.limits.memory_cap_bytes = None;
        session
            .eval_script("invisible(gc()); stopifnot(identical(.Random.seed,before))")
            .unwrap();
    }
}

#[test]
fn multinomial_density_is_a_closure_only() {
    Session::try_new().expect("initialize session").eval_script(
        r#"stopifnot(identical(typeof(stats::dmultinom),"closure"),
          identical(tryCatch(.Primitive("dmultinom"),error=conditionMessage),"no such primitive function"),
          identical(dmultinom(c(1,0),prob=c(0,1)),0),
          identical(dmultinom(c(0,1),prob=c(0,1)),1),
          identical(dmultinom(c(0,1),size=1,prob=c(0,1),log=TRUE),0))
"#,
    ).unwrap();
}
