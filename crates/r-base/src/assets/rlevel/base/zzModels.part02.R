# GNU's SSfol exactly — the first-order compartment closed form exactly as
# the arrangement arranges.
SSfol <- function(Dose, input, lKe, lKa, lCl, ...) {
    .expr4 <- Dose * exp((lKe + lKa) - lCl)
    .expr8 <- exp(-exp(lKe) * input)
    .expr12 <- exp(-exp(lKa) * input)
    .expr4 * (.expr8 - .expr12) / (exp(lKa) - exp(lKe))
}

