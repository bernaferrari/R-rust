use r_runtime::embed::PureSession;

#[test]
fn compiled_integer_loop_matches_interpreter_across_fallbacks() {
    let mut session = PureSession::try_new().expect("initialize session");
    assert_eq!(
        session
            .eval_output(include_str!("fixtures/compiled-integer-loop.R"))
            .unwrap(),
        "ok\n"
    );
}

#[test]
fn compiled_scalar_assignment_preserves_r_semantics() {
    let mut session = PureSession::try_new().expect("initialize session");
    assert_eq!(
        session
            .eval_output(include_str!("fixtures/compiled-scalar-assignment.R"))
            .unwrap(),
        "ok\n"
    );
    // Rport resolves compiled operators dynamically, including a mask
    // installed after cmpfun has built the arithmetic instruction.
    let output = session
        .eval_output(
            r#"
f <- compiler::cmpfun(function() {
    x <- 1L
    x <- x + (x %% 13L)
    x
})
stopifnot(identical(f(), 2L))
`%%` <- function(x, y) 8L
stopifnot(identical(f(), 9L))
cat("ok\n")
"#,
        )
        .unwrap();
    assert_eq!(output, "ok\n");
}

#[test]
fn compiled_closures_preserve_promises_dispatch_and_source_when_levels_change() {
    let mut s = PureSession::try_new().expect("initialize session");
    let output = s.eval_output(
        "old <- compiler::enableJIT(0)
         plain <- function(x) { x; x * 2 }
         compiled <- compiler::cmpfun(plain)
         stopifnot(identical(body(plain), body(compiled)), identical(environment(plain), environment(compiled)))
         for (level in 0:3) {
             compiler::enableJIT(level)
             calls <- 0L
             stopifnot(identical(compiled({calls <- calls + 1L; 3}), 6),
                       identical(calls, 1L), identical(compiled(c(3,4)), c(6,8)))
             stopifnot(identical(compiled(NA_real_), NA_real_))
             stopifnot(identical(compiler::enableJIT(-1L), level))
         }
         folded <- compiler::cmpfun(function() 2 + 3)
         stopifnot(identical(folded(), 5))
         `+` <- function(x,y) 91
         masked <- compiler::cmpfun(function() 2 + 3)
         stopifnot(identical(masked(), 91))
         rm(`+`)
         gc()
         stopifnot(identical(folded(), 5))
         compiler::enableJIT(old)
         cat('ok')",
    ).unwrap();
    assert!(output.ends_with("ok"), "{output}");
}

#[test]
fn jit_levels_are_private_to_each_session() {
    let mut a = PureSession::try_new().expect("initialize session");
    let mut b = PureSession::try_new().expect("initialize session");
    let before = b.eval_output("compiler::enableJIT(-1L)").unwrap();
    a.eval_output("compiler::enableJIT(2L)").unwrap();
    assert_eq!(
        a.eval_output("compiler::enableJIT(0L)").unwrap().trim(),
        "[1] 2"
    );
    assert_eq!(b.eval_output("compiler::enableJIT(-1L)").unwrap(), before);
}

#[test]
fn compiled_nested_callback_arithmetic_keeps_lazy_and_dynamic_fallbacks() {
    let mut s = PureSession::try_new().expect("initialize session");
    assert_eq!(
        s.eval_output(include_str!("fixtures/compiled-scalar-callback.R"))
            .unwrap(),
        "ok\n"
    );
}
