#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn compiled_loops_bind_counter_values_and_preserve_visibility() {
    Session::new()
        .eval_script(
            r##"
local({
    f <- compiler::cmpfun(function(x) {s <- 0L; for(i in x) s <- s + i; s})
    g <- compiler::cmpfun(function(x) {while(x < 5L) x <- x + 1L; x})
    h <- compiler::cmpfun(function(x) {for(i in x) x <- NULL; i})
    n <- 0L
    stopifnot(identical(f({n <- n + 1L; gc(); 1:10}), 55L), n == 1L,
              identical(f(integer()), 0L), identical(f(list(2L,4L,5L)), 11L),
              identical(g(1L),5L), identical(g(8L),8L),
              identical(h(factor(c("dog","cat"))), "cat"),is.null(h(NULL)))
    loop <- compiler::compile(quote(for(i in x) y <- i))
    e <- new.env()
    e$x <- 1:3
    current <- NULL
    writes <- list()
    makeActiveBinding("i", function(value){
        if (missing(value)) return(current)
        invisible(gc())
        writes[[length(writes)+1L]] <<- typeof(value)
        current <<- value
    },e)
    res <- withVisible(eval(loop,e))
    stopifnot(!res$visible,is.null(res$value),identical(e$y,3L),
              identical(writes,list("NULL","integer","integer","integer")))
    lockBinding("i",e)
    stopifnot(inherits(try(eval(loop,e),silent=TRUE),"try-error"))
})
local({
    f <- compiler::cmpfun(function(x) {s <- 0L; for(i in x) s <- s + i; s})
    g <- compiler::cmpfun(function(x) {while(x < 5L) x <- x + 1L; x})
    stopifnot(identical(tryCatch(f(environment()),error=conditionCall),
                        quote(for(i in x) s <- s + i)),
              identical(tryCatch(g(NA_integer_),error=conditionCall),
                        quote(while(x < 5L) x <- x + 1L)),
              identical(tryCatch(g(1:3),error=conditionCall),
                        quote(while(x < 5L) x <- x + 1L)))
})
`+.loop_operand` <- function(e1,e2) {
    stopifnot(identical(substitute(e1),quote(s)),identical(substitute(e2),quote(i)))
    unclass(e1) + unclass(e2)
}
sum_loop <- function(x) {s <- 0L; for(i in x) s <- s+i; s}
for (sum_fn in list(sum_loop, compiler::cmpfun(sum_loop))) {
    forced <- 0L
    got <- sum_fn({forced <- forced + 1L; list(structure(3L,class="loop_operand"),2L)})
    stopifnot(identical(got, 5L), forced == 1L)
}
"##,
        )
        .unwrap();
}
