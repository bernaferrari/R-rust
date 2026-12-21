use r_runtime::embed::PureSession;

/// GNU's findcontext discipline: break/next can never cross the closure
/// boundary — the jump errors at its own site as an ordinary catchable
/// condition rather than unwinding a caller's loop.
#[test]
fn break_next_error_at_site_exactly_as_gnu() {
    let mut session = PureSession::try_new().expect("initialize session");
    let script = r#"f <- function() { break }
cat(tryCatch(f(), error=conditionMessage), "\n")
cat(tryCatch({for(i in 1:2) { f() }; "loop-done"}, error=conditionMessage), "\n")
for(i in 1:5) { if(i == 2) break }; cat("after-break i:", i, "\n")
for(i in 1:4) { if(i %% 2 == 0) next; cat("odd", i, "\n") }
h <- function() { tryCatch(break, error=function(e) paste("caught:", conditionMessage(e))) }
cat(h(), "\n")
cat(tryCatch({break}, error=conditionMessage), "\n")
cat(tryCatch(lapply(1:2, function(x) break), error=conditionMessage), "\n")
n <- 0; while(TRUE) { n <- n + 1; if(n >= 3) break }; cat("while-n", n, "\n")
n <- 0; repeat { n <- n + 1; if(n >= 3) break }; cat("repeat-n", n, "\n")
k <- function() { next }
cat(tryCatch(k(), error=conditionMessage), "\n")
"#;
    let output = session.eval_output(script).unwrap();
    let msg = "no loop for break/next, jumping to top level";
    assert_eq!(
        output,
        format!(
            "{msg} \n\
             {msg} \n\
             after-break i: 2 \n\
             odd 1 \n\
             odd 3 \n\
             caught: {msg} \n\
             {msg} \n\
             {msg} \n\
             while-n 3 \n\
             repeat-n 3 \n\
             {msg} \n"
        )
    );
}
