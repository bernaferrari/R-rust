#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn comparison_attributes_coercion_and_operand_errors_to_distinct_calls() {
    Session::try_new().expect("initialize session").eval_script(r#"
f <- function(x) x < 3L
for (h in list(f, compiler::cmpfun(f))) {
    x <- list(NULL)
    e <- tryCatch(h(x), error=identity)
    stopifnot(identical(conditionMessage(e), "'list' object cannot be coerced to type 'integer'"),
              identical(conditionCall(e), quote(h(x))))
    for (x in list(new.env(), function() 1L, sum, pairlist(1L))) {
        e <- tryCatch(h(x), error=identity)
        stopifnot(identical(conditionMessage(e), "comparison (<) is possible only for atomic and list types"),
                  identical(conditionCall(e), quote(x < 3L)))
    }
    forced <- 0L
    answer <- h({forced <- forced + 1L; list(2L)})
    stopifnot(identical(answer, TRUE), forced == 1L)
}
"#).unwrap();
}

#[test]
fn ops_dispatch_precedes_vector_validation_and_forces_once() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
called <- 0L
Ops.comparison_probe <- function(e1, e2) {
    called <<- called + 1L
    stopifnot(identical(.Generic,"<"), is.environment(e1), identical(e2,3L))
    TRUE
}
f <- function(x) x < 3L
for (h in list(f, compiler::cmpfun(f))) {
    forced <- 0L
    x <- new.env()
    class(x) <- "comparison_probe"
    answer <- h({forced <- forced + 1L; x})
    stopifnot(identical(answer, TRUE), forced == 1L)
}
stopifnot(called == 2L)
"#,
        )
        .unwrap();
}

#[test]
fn list_comparison_uses_the_atomic_operand_type_on_either_side() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
f <- function(x,y) y == x
for (h in list(f, compiler::cmpfun(f))) {
    for (y in list(1L, 1, TRUE, 1+2i, as.raw(1))) {
        for (x in list(list(NULL),list(1:2),expression(1))) {
            e <- tryCatch(h(x,y),error=identity)
            stopifnot(identical(conditionMessage(e),
                                paste0("'list' object cannot be coerced to type '",typeof(y),"'")),
                      identical(conditionCall(e),quote(h(x,y))))
        }
    }
    stopifnot(identical(h(list(1+2i),1+2i),TRUE),
              identical(h(list(1L,3L),as.raw(1:2)),c(TRUE,FALSE)),
              identical(names(h(setNames(integer(),character()),NULL)),character()),
              identical(h(NULL,as.raw(1)),logical()),
              identical(h(as.raw(1),NULL),logical()),
              identical(h(list(NULL),integer()),logical()),
              identical(h(list(2L),"2"),TRUE))
}
"#,
        )
        .unwrap();
}
