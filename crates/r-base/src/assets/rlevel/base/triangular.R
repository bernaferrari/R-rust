## GNU base triangular index helpers. They are ordinary base closures over
## the matrix shape; row/col supply the index matrices whose comparison
## carries the dimensions through exactly as .row(d)/.col(d) does.
lower.tri <- function(x, diag = FALSE)
{
    d <- dim(x)
    if (length(d) != 2L)
        d <- dim(as.matrix(x))
    z <- matrix(TRUE, d[1L], d[2L])
    if (diag) row(z) >= col(z) else row(z) > col(z)
}

upper.tri <- function(x, diag = FALSE)
{
    d <- dim(x)
    if (length(d) != 2L)
        d <- dim(as.matrix(x))
    z <- matrix(TRUE, d[1L], d[2L])
    if (diag) row(z) <= col(z) else row(z) < col(z)
}
