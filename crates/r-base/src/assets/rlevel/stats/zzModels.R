# GNU's self-start response functions exactly — the closed-form evaluation
# exactly as the arrangements arrange.
SSlogis <- function(input, Asym, xmid, scal, ...) Asym / (1 + exp((xmid - input) / scal))
SSasymp <- function(input, Asym, R0, lrc, ...) Asym + (R0 - Asym) * exp(-exp(lrc) * input)
SSmicmen <- function(input, Vm, K, ...) Vm * input / (K + input)
SSgompertz <- function(x, Asym, b2, b3, ...) Asym * exp(-b2 * b3^x)
SSweibull <- function(x, Asym, Drop, lrc, pwr, ...) Asym - Drop * exp(-exp(lrc) * x^pwr)
SSfpl <- function(input, A, B, xmid, scal, ...) A + (B - A) / (1 + exp((xmid - input) / scal))
SSasympOff <- function(input, Asym, lrc, c0, ...) Asym * (1 - exp(-exp(lrc) * (input - c0)))
SSasympOrig <- function(input, Asym, lrc, ...) Asym * (1 - exp(-exp(lrc) * input))
SSbiexp <- function(input, A1, lrc1, A2, lrc2, ...) A1 * exp(-exp(lrc1) * input) + A2 * exp(-exp(lrc2) * input)

