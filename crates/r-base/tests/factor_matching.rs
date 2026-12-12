#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn match_and_membership_use_factor_labels_before_common_type_coercion() {
    Session::new()
        .eval_script(
            r#"
x <- factor(c("b", "a", NA))
tab <- c("a", "b", NA)
stopifnot(
 identical(match(x, tab), c(2L, 1L, 3L)),
 identical(match(tab, x), c(2L, 1L, 3L)),
 identical(x %in% c("a", NA), c(FALSE, TRUE, TRUE)),
 identical(match(x, 1:2), rep(NA_integer_, 3L)),
 identical(match(x, tab, incomparables="a"), c(2L, NA_integer_, 3L)),
 identical(match(factor(c("a","b"), levels=c("b","a")), ordered(c("a","b"))), 1:2),
 identical(match(factor(c("FALSE","TRUE")), c(FALSE,TRUE), incomparables=FALSE), 1:2),
 identical(match(factor(c("2","1")),1:2), c(2L,1L))
)
bad <- structure(9L, levels="a", class="factor")
stopifnot(
 identical(tryCatch(match(bad,"a"), error=conditionMessage), "malformed factor"),
 identical(tryCatch("x" %in% bad, error=conditionMessage), "malformed factor"),
 identical(match(bad,character()), NA_integer_),
 identical(match(character(),bad), integer())
)
"#,
        )
        .unwrap();
}

#[test]
fn empty_table_match_checks_the_result_before_reserving() {
    let mut session = Session::new();
    session.eval_script("x <- rep(1L,100000L)").unwrap();
    session.heap.limits.memory_cap_bytes = Some(session.heap.payload_bytes() + 120000);
    let error = session.eval_script("match(x,character())").unwrap_err();
    assert!(
        error.to_string().contains("memory limit exceeded"),
        "{error}"
    );
    assert!(!session.heap.limits.memory_cap_tripped);
    assert_eq!(session.eval_script("1L").unwrap(), "[1] 1\n");
}
