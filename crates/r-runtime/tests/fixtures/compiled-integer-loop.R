local({
    run <- function(values, delta) {
        scale <- delta
        total <- 0
        for (i in values) {
            total <- total + i * scale
        }
        list(total = total, i = i)
    }
    old <- compiler::enableJIT(0L)
    on.exit(compiler::enableJIT(old))
    # Include a complete scalar loop, a prefix before NA, and a vector
    # operand that sends every iteration through ordinary evaluation.
    inputs <- list(1:200, c(1L, 2L, NA_integer_, 7L), c(19L, 2L, 8L))
    deltas <- list(3L, c(2L, 5L))
    expected <- lapply(inputs, function(v) lapply(deltas, function(d) run(v, d)))
    compiler::enableJIT(3L)
    actual <- lapply(inputs, function(v) lapply(deltas, function(d) run(v, d)))
    stopifnot(identical(actual, expected))

    total <- 0L
    suppressWarnings(for (i in c(1L, 2L, 2147483647L, 3L)) total <- total + i)
    stopifnot(identical(total, NA_integer_), identical(i, 3L))

    masked <- function() {
        total <- 0
        assign("+", function(x, y) 99, envir = environment())
        for (i in 1:3) total <- total + i
        list(total, i)
    }
    stopifnot(identical(masked(), list(99, 3L)))
    cat("ok\n")
})
