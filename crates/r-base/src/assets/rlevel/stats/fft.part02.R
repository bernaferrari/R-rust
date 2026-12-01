# GNU's mvfft/nextn exactly — registered native column transforms and
# highly-composite length lattice.
mvfft <- function(z, inverse = FALSE) .Call(C_mvfft, z, inverse)

nextn <- function(n, factors = c(2, 3, 5)) .Call(C_nextn, n, factors)
