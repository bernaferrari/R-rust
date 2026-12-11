# Adapted from GNU R src/library/base/R (GPL-2.0-or-later).
sequence <- function (nvec, ...)
UseMethod("sequence")

sequence.default <- function (nvec, from = 1L, by = 1L, recycle = Sys.getenv("R_sequence_recycle", "false"), ...)
{
    .Internal(sequence(as.integer(nvec), as.integer(from), as.integer(by), if (missing(recycle)) 0L else as.logical(recycle)))
}
