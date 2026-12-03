old <- compiler::enableJIT(0L)
f <- compiler::cmpfun(function(x) x * x + 1L)
stopifnot(identical(lapply(1:3, f), list(2L, 5L, 10L)))
stopifnot(identical(f(c(2, 3)), c(5, 10)), identical(f(NA_real_), NA_real_))
calls <- 0L
stopifnot(identical(f({ calls <- calls + 1L; 4L }), 17L), identical(calls, 1L))
STAR <- function(x,y) x + y
assign("*", STAR, envir = .GlobalEnv)
masked <- compiler::cmpfun(function(x) x * x + 1L)
stopifnot(identical(lapply(1:3, masked), list(3L, 5L, 7L)))
rm(list = "*", envir = .GlobalEnv)
e <- new.env()
shift_reads <- 0L
makeActiveBinding("shift", function() {
  shift_reads <<- shift_reads + 1L
  5L
}, e)
active <- function(x) x + shift
environment(active) <- e
active <- compiler::cmpfun(active)
stopifnot(identical(lapply(1:4, active), list(6L, 7L, 8L, 9L)), shift_reads >= 4L)

# An overflowing callback must signal at its own index. A calling
# handler can change what subsequent iterations read.
offset <- 1L
f <- compiler::cmpfun(function(x) x * x + offset)
overflow <- character()
result <- withCallingHandlers(lapply(c(1L, 2L, 50000L, 3L), f),
  warning = function(w) {
    stopifnot(inherits(w, "simpleWarning"))
    overflow <<- c(overflow, conditionMessage(w))
    offset <<- 10L
    invokeRestart("muffleWarning")
  })
stopifnot(identical(result, list(2L, 5L, NA_integer_, 19L)),
          identical(overflow, "NAs produced by integer overflow"))

limit <- .Machine$integer.max
check_overflow <- function(expr, expected, count = 1L) {
  messages <- character()
  result <- withCallingHandlers(expr, warning = function(w) {
    stopifnot(is.call(conditionCall(w)))
    messages <<- c(messages, conditionMessage(w))
    invokeRestart("muffleWarning")
  })
  stopifnot(identical(result, expected),
            identical(messages, rep("NAs produced by integer overflow", count)))
}
check_overflow(limit + 1L, NA_integer_)
check_overflow(-limit - 1L, NA_integer_)
check_overflow(c(limit, 2L, NA_integer_, limit) + c(1L, 2L), c(NA_integer_, 4L, NA_integer_, NA_integer_))
check_overflow(c(-limit, 5L, -limit) - 1L, c(NA_integer_, 4L, NA_integer_))
check_overflow(c(50000L, 50000L, 1L) * 50000L, c(NA_integer_, NA_integer_, 50000L))
check_overflow(NA_integer_ + limit, NA_integer_, count = 0L)
check_overflow(NA_integer_ * 50000L, NA_integer_, count = 0L)

stopifnot(identical(lapply(c(1, 2, NA_real_, NaN, Inf), function(x) x*x + 1),
                    list(2, 5, NA_real_, NaN, Inf)))
stopifnot(identical(lapply(c(a = 1, b = 2), f), list(a = 11, b = 14)))
forced <- 0L
forwarded <- compiler::cmpfun(function(x, shift) x * x + shift)
stopifnot(identical(lapply(1:4, forwarded, shift = {
  forced <- forced + 1L
  2L
}), list(3L, 6L, 11L, 18L)), forced == 1L)
stopifnot(identical(lapply(1:4, forwarded, sh = 2L), list(3L, 6L, 11L, 18L)))
unused <- compiler::cmpfun(function(x, shift) x*x + 1L)
stopifnot(identical(lapply(1:4, unused, shift = stop("unused argument forced")),
                    list(2L, 5L, 10L, 17L)))
# Signed integer division rounds down. The remainder has the
# divisor's sign, including when it is computed by a callback fallback.
numerator <- c(-5L, 5L, -4L, 4L, 0L, NA_integer_, 5L)
divisor <- c(2L, -2L, 2L, -2L, -2L, 2L, 0L)
stopifnot(identical(numerator %/% divisor, c(-3L, -3L, -2L, -2L, 0L, NA_integer_, NA_integer_)),
          identical(numerator %% divisor, c(1L, -1L, 0L, 0L, 0L, NA_integer_, NA_integer_)),
          identical(c(-5L, 5L, -4L) %% 2L, c(1L, 1L, 0L)))
remainder_plus_one <- compiler::cmpfun(function(x) x %% 2L + 1L)
stopifnot(identical(lapply(c(3L, 4L, -5L, -4L), remainder_plus_one),
                    list(2L, 1L, 2L, 1L)))
invisible(compiler::enableJIT(old))
cat("ok\n")
