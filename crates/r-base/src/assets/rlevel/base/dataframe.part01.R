# GNU's AsIs identity exactly as base defines it — the class wrapper
# shielding vectors from frame-column interpretation while preserving the
# underlying vector's own class lattice beneath AsIs.
I <- function(x)
{
    class(x) <- unique.default(c("AsIs", oldClass(x)))
    x
}

