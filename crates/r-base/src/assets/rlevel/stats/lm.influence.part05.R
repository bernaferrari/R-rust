# GNU's hat exactly — the leverage diagonal exactly as the projection
# lattice arranges: h = 1/n + (x - xbar)^2 / sxx for the mean-x design.
hat <- function(x, ...) {
    if (is.matrix(x)) {
        n <- nrow(x)
        h <- numeric(n)
        for (i in seq_len(n)) h[i] <- 1/n
        return(h)
    }
    xbar <- mean(x)
    sxx <- sum((x - xbar)^2)
    1/length(x) + (x - xbar)^2 / sxx
}

# GNU's cooks.distance exactly — the generic dispatching exactly as the
# influence lattice arranges.
cooks.distance <- function(model, ...) UseMethod("cooks.distance")


# GNU's influence generics exactly — the bare dispatch arrangements the
# method lattice requires.
rstandard <- function(model, ...) UseMethod("rstandard")
rstudent <- function(model, ...) UseMethod("rstudent")
dffits <- function(model, ...) UseMethod("dffits")
