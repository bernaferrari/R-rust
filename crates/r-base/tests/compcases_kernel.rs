#![forbid(unsafe_code)]
use r_base::session::Session;
#[test]
fn complete_cases_counts_rows_and_checks_shapes_before_scanning() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
msg <- function(expr) tryCatch({force(expr); "unexpected success"}, error=conditionMessage)
mismatch <- "not all arguments have the same length"
stopifnot(
    identical(msg(complete.cases(list())), "no input has determined the number of cases"),
    identical(complete.cases(list(), NULL, c(1, NA, 3)), c(TRUE, FALSE, TRUE)),
    identical(complete.cases(integer()), logical()),
    identical(msg(complete.cases(list(integer(), 1:2))), mismatch),
    identical(msg(complete.cases(list(1:2, integer()))), mismatch),
    identical(msg(complete.cases(list(NULL))), "invalid 'type' (unknown) of argument"),
    identical(msg(complete.cases(raw(2))), "invalid 'type' (raw) of argument"),
    identical(msg(complete.cases(raw(2), 1:3)), mismatch),
    identical(msg(complete.cases(new.env())), "invalid 'type' (environment) of argument"),
    identical(complete.cases(list(matrix(c(1,2,NA,4), nrow=2L), c(FALSE,TRUE))), c(FALSE,TRUE)),
    identical(complete.cases(data.frame(x=I(matrix(c(1,2,NA,4),nrow=2L)))), c(FALSE,TRUE)),
    identical(complete.cases(matrix(integer(), 3L, 0L)), rep(TRUE,3L)),
    identical(complete.cases(data.frame(x=1:3)[FALSE]), rep(TRUE,3L))
)
"#,
        )
        .unwrap();
}

#[test]
fn complete_cases_denies_large_empty_matrix_output_before_allocation() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script("x <- matrix(integer(), 1000000L, 0L)")
        .unwrap();
    session.heap.limits.memory_cap_bytes = Some(session.heap.payload_bytes() + 512 * 1024);
    for call in ["complete.cases(x)", ".External(stats:::C_compcases,x)"] {
        let err = session.eval_script(call).unwrap_err();
        assert!(err.to_string().contains("memory limit exceeded"), "{err}");
        assert!(!session.heap.limits.memory_cap_tripped);
    }
    session
        .eval_script("stopifnot(identical(complete.cases(c(NA,1)),c(FALSE,TRUE)))")
        .unwrap();
}
