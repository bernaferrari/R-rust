## GNU's rWishart entry exactly — validation and sampling live in the
## registered native routine so large degrees of freedom do not multiply
## matrices through the interpreted replacement lattice.
rWishart <- function(n, df, Sigma) .Call(C_rWishart, n, df, Sigma)
