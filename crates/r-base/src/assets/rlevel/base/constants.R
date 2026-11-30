# GNU's machine constants exactly as machine.c computes them for IEEE-754
# doubles — the values are architecture-fixed for the binary64 arithmetic
# every conforming platform carries.
.Machine <- list(
    double.eps = 2^-52,
    double.neg.eps = 2^-53,
    double.xmin = 2.2250738585072014e-308,
    double.xmax = (2 - 2^-52) * 2^1023,
    double.base = 2L,
    double.digits = 53L,
    double.rounding = 5L,
    double.guard = 0L,
    double.ulp.digits = -52L,
    double.neg.ulp.digits = -53L,
    double.exponent = 11L,
    double.min.exp = -1021L,
    double.max.exp = 1024L,
    integer.max = 2147483647L,
    sizeof.long = 8L,
    sizeof.longlong = 8L,
    sizeof.longdouble = 16L,
    sizeof.pointer = 8L,
    sizeof.time_t = 8L
)

