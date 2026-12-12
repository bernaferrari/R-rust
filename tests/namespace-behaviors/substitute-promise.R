capture <- function(x) base::substitute(x + x)
dput(capture(stop("must remain unforced")))
