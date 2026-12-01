# GNU's fft exactly — the registered native transform with the inverse
# sign lattice and all dimension/attribute preservation of fourier.c.
fft <- function(z, inverse = FALSE) .Call(C_fft, z, inverse)
