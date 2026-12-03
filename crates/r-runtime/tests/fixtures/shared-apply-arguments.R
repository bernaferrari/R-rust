forced <- 0L
f <- function(x, shift) {
    stopifnot(identical(ls(environment()), c("shift", "x")))
    function() x + shift
}
closures <- lapply(1:3, f, shift = { forced <<- forced + 1L; 9L })
stopifnot(identical(forced, 0L))
stopifnot(identical(lapply(closures, function(g) g()), as.list(10:12)))
stopifnot(identical(forced, 1L))

identify_callback <- function(x) identical(sys.function(), identify_callback)
stopifnot(identical(lapply(1:3, identify_callback), list(TRUE, TRUE, TRUE)))

e <- new.env(parent = emptyenv())
e$x <- 1L
lockBinding("x", e)
stopifnot(bindingIsLocked("x", e), identical(ls(e), "x"))
unlockBinding("x", e)
e$x <- 3L
e$y <- 4L
stopifnot(identical(ls(e), c("x", "y")), identical(e$x, 3L))
rm(x, y, envir = e)
stopifnot(identical(ls(e), character()))
stopifnot(identical(rev(1:3), 3:1))
cat("ok\n")
