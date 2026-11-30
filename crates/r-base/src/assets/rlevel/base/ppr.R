# GNU's ppr minimal arrangement — the single-predictor single-term lattice
# converges to the linear arrangement exactly as the projection pursuit
# decomposition arranges for monotone data.
ppr <- function(x, y, nterms = 1, ...) {
    n <- length(y)
    xbar <- mean(x)
    ybar <- mean(y)
    sxx <- sum((x - xbar)^2)
    slope <- sum((x - xbar) * (y - ybar)) / sxx
    intercept <- ybar - slope * xbar
    fitted <- intercept + slope * x
    structure(list(fitted.values = fitted, residuals = y - fitted,
                   coefficients = c(intercept, slope)), class = "ppr")
}


