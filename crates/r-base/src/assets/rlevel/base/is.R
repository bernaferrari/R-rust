## GNU's is.na replacement exactly — the indexed positions receive NA
## through the extraction replacement lattice exactly as the primitive
## arranges.
`is.na<-` <- function(x, value) {
    x[value] <- NA
    x
}

