#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn disallow_mutation_with_nested_handlers_without_losing_the_stack() {
    let mut session = Session::try_new().expect("initialize session");
    let full = session.eval_full(
        r##"
### globalCallingHandlers() when being called inside withCallingHandlers(),  PR#18257
globalCallingHandlers(NULL)
stopifnot(identical(globalCallingHandlers(), list()))
## Register a global calling handler for messages
globalCallingHandlers(message = function(m) {
  cat("Hey, message :", conditionMessage(m))
  invokeRestart("muffleMessage")
})
h1 <- globalCallingHandlers()
## Confirm that it is registered
stopifnot(is.list(h1), length(h1) == 1, is.function(h1$message))
## and verify it works
stopifnot(identical(capture.output(message("boom")), "Hey, message : boom"))
## Now try to remove all global calling handlers while having active
## calling handlers; gives a non-tryCatch()able (!) error, hence:
op <- options(catch.script.errors = TRUE) # careful!!
## ... "should not be called with handlers on the stack"  [as expected]
withCallingHandlers(globalCallingHandlers(NULL), foo = identity)
options(op)# revert to sanity.  Then:
h2 <- globalCallingHandlers()
globalCallingHandlers(NULL)# unregister all
stopifnot(identical(h1, h2))
## h2 was empty list() erroneously in R versions <= 4.1.x
"##,
    );
    assert!(full.error.is_none(), "{}", full.stderr);
    assert!(
        full.stderr
            .contains("should not be called with handlers on the stack"),
        "{}",
        full.stderr
    );
    assert!(
        full.stderr
            .ends_with("Calls: withCallingHandlers -> globalCallingHandlers\n"),
        "{}",
        full.stderr
    );
    session.eval_script(r##"
globalCallingHandlers(NULL)
globalCallingHandlers(foo=identity)
msg <- "should not be called with handlers on the stack"
stopifnot(identical(globalCallingHandlers(), withCallingHandlers(globalCallingHandlers(), bar=identity)),
          identical(tryCatch(globalCallingHandlers(NULL),error=conditionMessage), msg),
          identical(tryCatch(globalCallingHandlers(bar=identity),error=conditionMessage), msg),
          identical(tryCatch(globalCallingHandlers(bar=1),error=conditionMessage), "condition handlers must be functions"),
          identical(names(globalCallingHandlers()), "foo"))
"##).unwrap();
}

#[test]
fn calling_handlers_contribute_one_trace_entry_per_invocation() {
    let mut session = Session::try_new().expect("initialize session");
    let full = session.eval_full(
        r##"
options(catch.script.errors=TRUE)
f <- function() globalCallingHandlers(NULL)
g <- function() withCallingHandlers(f(), foo=identity, bar=identity)
g()
withCallingHandlers(withCallingHandlers(f(), foo=identity), bar=identity)
f()
"##,
    );
    assert!(full.error.is_none(), "{}", full.stderr);
    assert_eq!(
        full.stderr
            .lines()
            .filter(|s| s.starts_with("Calls:"))
            .collect::<Vec<_>>(),
        [
            "Calls: g -> withCallingHandlers -> f -> globalCallingHandlers",
            "Calls: withCallingHandlers -> withCallingHandlers -> f -> globalCallingHandlers",
        ]
    );
}

#[test]
fn nested_calls_observe_the_handler_closure_but_evaluate_in_the_caller() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
stopifnot(typeof(withCallingHandlers) == "closure")
h <- function() {
    k <- sys.nframe() - 1L
    stopifnot(identical(parent.frame(), outer),
              identical(sys.parent(), k - 1L),
              identical(sys.function(k), withCallingHandlers),
              identical(sys.call(k), quote(withCallingHandlers(h(), foo = identity))),
              identical(sys.calls()[[k]], sys.call(k)))
    e <- sys.frame(k)
    gc()
    stopifnot(!identical(e, outer), identical(e$parentenv, outer),
              identical(e$classes, "foo"), identical(e$handlers, list(foo = identity)))
    k
}
outer <- globalenv()
value <- withCallingHandlers(h(), foo=identity)
stopifnot(identical(value, 1L))
g <- function() {
    outer <<- environment()
    withCallingHandlers(h(), foo=identity)
}
value <- g()
stopifnot(identical(value, 2L))
n <- 0L
handler <- function(m) {n <<- n+1L; invokeRestart("muffleMessage")}
withCallingHandlers(message("one"), message=handler)
stopifnot(n == 1L, identical(withCallingHandlers(sys.nframe()), 0L))
invisible(tryCatch(withCallingHandlers(stop("unwind"), message=handler), error=identity))
globalCallingHandlers(NULL)
"##,
        )
        .unwrap();
}
