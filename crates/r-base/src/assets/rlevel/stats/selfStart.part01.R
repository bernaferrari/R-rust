# GNU's selfStart exactly — the classed function with the parameter
# names lattice.
selfStart <- function(model, initial, parameters, ...) {
    structure(model, class = c("selfStart", "function"),
              initial = initial, pnames = parameters)
}

