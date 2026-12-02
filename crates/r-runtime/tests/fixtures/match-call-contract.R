{
    f <- function(alpha, beta = 2) match.call()
    stopifnot(identical(f(be = 4, 1), quote(f(alpha = 1, beta = 4))),
              identical(match.call(f, quote(other(be = 4, 1))),
                        quote(other(alpha = 1, beta = 4))),
              identical(match.call(f, quote(other(beta = 4))),
                        quote(other(beta = 4))))

    generic <- function(x, ...) UseMethod("generic")
    generic.probe <- function(x, ...) match.call()
    stopifnot(identical(generic(structure(1, class = "probe"), k = 3),
                        quote(generic.probe(x = structure(1, class = "probe"), k = 3))))

    dots <- function(...) match.call(call = quote(dots(..., ...)))
    forward <- function(...) dots(...)
    stopifnot(identical(forward(1, 2), quote(dots(1, 2))),
              identical(forward(stop("unforced")), quote(dots(..1))))

    packed <- function(x, ..., after) match.call(expand.dots = FALSE)
    stopifnot(identical(packed(1, z = 2, after = 3),
                        as.call(list(as.name("packed"), x = 1, ... = pairlist(z = 2), after = 3))))
    stopifnot(identical(match.call(function(x, ...) {}, expression(f(1, z = stop("unforced")))),
                        quote(f(x = 1, z = stop("unforced")))))
    stopifnot(identical(body(alist), quote(as.list(sys.call())[-1L])),
              identical(alist(stop("unforced"), z = 3), list(quote(stop("unforced")), z = 3)))
    TRUE
}
