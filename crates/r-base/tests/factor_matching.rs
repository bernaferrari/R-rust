#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn match_and_membership_use_factor_labels_before_common_type_coercion() {
    Session::try_new()
        .expect("initialize session")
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
    let mut session = Session::try_new().expect("initialize session");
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

#[test]
fn factor_matches_formals_and_preserves_the_supplied_level_set() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
x <- c(2, 1, NA, NaN)
stopifnot(
    identical(levels(factor(x, levels=c(2,1), exclude=NULL)), c("2", "1")),
    identical(levels(factor(x, levels=NULL)), character()),
    identical(levels(factor(x, exclude=NULL)), c("1", "2", NA_character_, "NaN")),
    identical(levels(factor(c(NaN, NA_real_), exclude=NULL)), c("NaN", NA_character_)),
    identical(as.integer(factor(levels=1:2, x=c(2,1))), c(2L,1L)),
    identical(levels(factor(c(2,1), lev=c(2,1))), c("2", "1"))
)
"#,
        )
        .unwrap();
}

#[test]
fn factor_conversions_evaluate_the_input_once() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
n <- 0L
input <- function() { n <<- n + 1L; c(1,2) }
a <- as.factor(input())
b <- as.ordered(input())
c <- addNA(input(), ifany=TRUE)
stopifnot(n == 3L, is.factor(a), is.ordered(b), identical(a,c),
          identical(addNA(1:2, TRUE), factor(1:2)))
"#,
        )
        .unwrap();
}

#[test]
fn ordered_factors_and_missing_levels_preserve_their_identity() {
    Session::try_new().expect("initialize session").eval_script(r#"
x <- ordered(c(a="b", b=NA), levels=c("b", "a"))
y <- addNA(x)
mixed <- structure(c(1L,2L,NA_integer_), levels=c("b",NA_character_), class="factor")
bad <- structure(c(1L,9L), levels=c("a","b"), class="factor")
stopifnot(identical(as.ordered(x), x), is.ordered(y), identical(names(y), names(x)),
          identical(levels(y), c("b","a",NA_character_)),
          identical(as.integer(addNA(mixed)), c(1L,2L,2L)),
          identical(tryCatch(as.ordered(bad), error=conditionMessage), "malformed factor"),
          identical(tryCatch(interaction(bad, drop=TRUE), error=conditionMessage), "malformed factor"))
"#).unwrap();
}

#[test]
fn direct_levels_require_unique_values_but_factor_labels_can_merge() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
dup <- function(v) tryCatch(`levels<-`(1:2, v), error=conditionMessage)
x <- ordered(c("a", "b"))
levels(x) <- c("NA", "NA")
stopifnot(
    identical(dup(c(1L, 1L)), "factor level [2] is duplicated"),
    identical(dup(c("a","b","b")), "factor level [3] is duplicated"),
    identical(dup(c(NA_character_,NA_character_)), "factor level [2] is duplicated"),
    identical(levels(factor(c("a","b"), labels=c("u","u"))), "u"),
    identical(levels(x), "NA"), is.ordered(x)
)
"#,
        )
        .unwrap();
}

#[test]
fn interaction_is_a_base_closure_and_merges_colliding_labels() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
x <- interaction(c("a.b", "a"), c("c", "b.c"))
stopifnot(
    identical(typeof(interaction), "closure"),
    identical(tryCatch(.Primitive("interaction"), error=conditionMessage),
              "no such primitive function"),
    identical(levels(x), c("a.b.c", "a.b.b.c", "a.c")),
    identical(as.integer(x), c(1L, 1L))
)
"#,
        )
        .unwrap();
}
