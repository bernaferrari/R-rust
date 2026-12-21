#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn makeclosure_registers_the_nested_program_before_assignment() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
local({
    e <- new.env()
    install <- compiler::compile(quote(f <- function(q, n=2L) q * n))
    load <- unserialize(serialize(install,NULL))
    x <- withVisible(eval(load, e))
    invisible(gc())
    stopifnot(!x$visible, identical(x$value,e$f),
              identical(typeof(.Internal(bodyCode(e$f))),"bytecode"),
              identical(environment(e$f),e), identical(body(e$f),quote(q*n)),
              identical(e$f(6L),12L))
    lockBinding("f", e)
    stopifnot(inherits(try(eval(load,e),silent=TRUE),"try-error"))
    received <- NULL
    makeActiveBinding("f", function(value) {
        invisible(gc())
        received <<- value
    }, active <- new.env())
    eval(load,active)
    stopifnot(identical(typeof(.Internal(bodyCode(received))),"bytecode"),
              identical(environment(received),active),identical(received(10L),20L))
})
"##,
        )
        .unwrap();
}
