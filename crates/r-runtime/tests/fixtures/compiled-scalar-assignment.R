local({
    jit <- compiler::enableJIT(3L)
    on.exit(compiler::enableJIT(jit))
    loop <- function(n) {
        total <- 0
        for (i in seq_len(n)) total <- total + (i %% 13L)
        total
    }
    stopifnot(identical(loop(200L), 1185))

    f <- compiler::cmpfun(function(value) {
        total <- 0
        total <- total + (value %% 13L)
        total
    })
    hits <- 0L
    stopifnot(identical(f({ hits <- hits + 1L; 29L }), 3),
              identical(hits, 1L),
              identical(f(c(29L, 31L)), c(3, 5)),
              identical(f(NA_integer_), NA_real_))

    check <- function() {
        x <- 1L
        total <- 0
        total <- total + (x %% 13L)
        total
    }
    stopifnot(identical(check(), 1))
    assign("%%", function(x, y) 8L, envir = environment(check))
    stopifnot(identical(compiler::cmpfun(check)(), 8))
    rm("%%", envir = environment(check))

    locked <- compiler::cmpfun(function() {
        x <- 1L
        lockBinding("x", environment())
        tryCatch({ x <- x + 2L; FALSE }, error = function(e) TRUE)
    })
    stopifnot(identical(locked(), TRUE))

    active <- compiler::cmpfun(function() {
        slot <- 0L
        makeActiveBinding("x", function(value) {
            if (missing(value)) slot else slot <<- value
        }, environment())
        x <- x + (4L %% 3L)
        slot
    })
    stopifnot(identical(active(), 1L))
    cat("ok\n")
})
