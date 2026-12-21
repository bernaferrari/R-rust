#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn locked_replacement_preserves_binding_after_evaluating_setters() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"

## Attempting to modify an object in a locked binding could succeed
## before signaling an error:
foo <- function() {
    zero <- 0           ## to fool constant folding
    x <- 1 + zero       ## value of 'x' has one reference
    lockBinding("x", environment())
    tryCatch(x[1] <- 2, ## would modify the value, then signal an error
             error = function(e) NULL)
    stopifnot(identical(x, 1))
}
foo()
test <- function() {
    events <- character()
    tick <- function(e) { events <<- c(events,e); 1L }
    x <- 1 + 0
    lockBinding("x", environment())
    msg <- "cannot change value of locked binding for 'x'"
    err <- tryCatch(x[tick("index")] <- tick("rhs") + 1, error=conditionMessage)
    stopifnot(identical(err,msg), identical(x,1), bindingIsLocked("x",environment()))
    `change<-` <- function(x,value) { tick("setter"); value }
    err <- tryCatch(change(x) <- tick("rhs") + 1, error=conditionMessage)
    stopifnot(identical(err,msg), identical(x,1))
    f <- function() x[tick("index")] <<- tick("outer") + 1
    err <- tryCatch(f(),error=conditionMessage)
    stopifnot(identical(err,msg), identical(x,1),
              identical(events,c("rhs","index","rhs","setter","outer","index")))
    g <- function() { x[1] <- 3; x }
    stopifnot(identical(g(),3), identical(x,1), bindingIsLocked("x",environment()))
}
test()
 "#,
        )
        .unwrap();
}
