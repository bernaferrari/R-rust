## GNU machine.c exposes these additional fields when long double uses
## the 64-bit significand and 15-bit exponent of x87 extended precision.
.Machine$sizeof.longdouble <- 16L
.Machine <- c(.Machine, list(
    longdouble.eps = 2^-63,
    longdouble.neg.eps = 2^-64,
    longdouble.digits = 64L,
    longdouble.rounding = 5L,
    longdouble.guard = 0L,
    longdouble.ulp.digits = -63L,
    longdouble.neg.ulp.digits = -64L,
    longdouble.exponent = 15L,
    longdouble.min.exp = -16382L,
    longdouble.max.exp = 16384L
))
