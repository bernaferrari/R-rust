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
invisible(compiler::enableJIT(old))
cat("ok\n")
