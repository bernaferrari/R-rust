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

# Overflow must fall back at its own index, after the preceding result.
offset <- 1L
f <- compiler::cmpfun(function(x) x * x + offset)
stopifnot(identical(suppressWarnings(lapply(c(1L, 2L, 50000L, 3L), f)),
                    list(2L, 5L, NA_integer_, 10L)))
offset <- 10L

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
invisible(compiler::enableJIT(old))
cat("ok\n")
