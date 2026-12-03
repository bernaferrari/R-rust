local({
    forces <- 0L
    inspect <- function(value = 7L) {
        expr <- substitute(value)
        omitted <- missing(value)
        n <- nargs()
        list(expr = expr, omitted = omitted, n = n, pair = c(value, value))
    }
    pos <- inspect({ forces <- forces + 1L; 5L })
    stopifnot(
        identical(pos$expr, quote({ forces <- forces + 1L; 5L })),
        identical(pos$omitted, FALSE),
        identical(pos$n, 1L),
        identical(pos$pair, c(5L, 5L)),
        identical(forces, 1L)
    )
    absent <- inspect()
    stopifnot(identical(absent$omitted, TRUE),
              identical(absent$n, 0L),
              identical(absent$pair, c(7L, 7L)))
    stopifnot(identical(inspect(val = 4L)$pair, c(4L, 4L)))

    replay <- function(...) inspect(...)
    hinted <- replay({ forces <- forces + 1L; 8L })
    stopifnot(identical(hinted$pair, c(8L, 8L)), identical(forces, 2L))

    generic <- function(x) UseMethod("generic")
    generic.integer <- function(x) {
        stopifnot(nargs() == 1L)
        x + 1L
    }
    stopifnot(identical(generic(41L), 42L))
    callbacks <- lapply(setNames(1:3, letters[1:3]), function(x) x + 1L)
    stopifnot(identical(callbacks, list(a = 2L, b = 3L, c = 4L)))
    cat("ok\n")
})
