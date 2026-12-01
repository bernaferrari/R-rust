# GNU's methods::kronecker is an S4 standardGeneric whose default ANY,ANY
# method delegates to base's numeric implementation whenever neither input
# is S4. The pure bootstrap cannot yet materialize that recursive S4
# generic object from the lazy database (forcing it is cyclic), so the
# compatibility overlay binds the same default numeric implementation in
# the methods namespace. This preserves resolution order: package:methods
# still shadows base exactly as GNU, while the numeric surface reaches the
# working converted implementation instead of the corrupt lazy object.
kronecker <- function(X, Y, FUN = "*", make.dimnames = FALSE, ...) {
    base::kronecker(X, Y, FUN = FUN, make.dimnames = make.dimnames, ...)
}
