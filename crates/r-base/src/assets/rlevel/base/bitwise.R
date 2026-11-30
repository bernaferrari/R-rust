# GNU's bitwise lattice exactly — two's complement arithmetic exactly as
# the unsigned arrangement arranges, NA propagating through.
.bitw_unsigned <- function(v) {
    v <- as.numeric(v)
    ifelse(is.na(v), NA_real_, ifelse(v < 0, v + 4294967296, v))
}
.bitw_signed <- function(u) {
    ifelse(is.na(u), NA_integer_, as.integer(ifelse(u >= 2147483648, u - 4294967296, u)))
}
bitwNot <- function(a) {
    u <- .bitw_unsigned(a)
    .bitw_signed(ifelse(is.na(u), NA_real_, 4294967295 - u))
}
bitwAnd <- function(a, b) {
    ua <- .bitw_unsigned(a); ub <- .bitw_unsigned(b)
    len <- max(length(ua), length(ub))
    out <- numeric(len)
    for (i in 1:len) {
        x <- ua[((i - 1) %% length(ua)) + 1]; y <- ub[((i - 1) %% length(ub)) + 1]
        if (is.na(x) || is.na(y)) { out[i] <- NA_real_; next }
        acc <- 0
        for (bit in 0:31) {
            ba <- floor(x / 2^bit) %% 2
            bb <- floor(y / 2^bit) %% 2
            if (ba == 1 && bb == 1) acc <- acc + 2^bit
        }
        out[i] <- acc
    }
    .bitw_signed(out)
}
bitwOr <- function(a, b) {
    ua <- .bitw_unsigned(a); ub <- .bitw_unsigned(b)
    len <- max(length(ua), length(ub))
    out <- numeric(len)
    for (i in 1:len) {
        x <- ua[((i - 1) %% length(ua)) + 1]; y <- ub[((i - 1) %% length(ub)) + 1]
        if (is.na(x) || is.na(y)) { out[i] <- NA_real_; next }
        acc <- 0
        for (bit in 0:31) {
            ba <- floor(x / 2^bit) %% 2
            bb <- floor(y / 2^bit) %% 2
            if (ba == 1 || bb == 1) acc <- acc + 2^bit
        }
        out[i] <- acc
    }
    .bitw_signed(out)
}
bitwXor <- function(a, b) {
    ua <- .bitw_unsigned(a); ub <- .bitw_unsigned(b)
    len <- max(length(ua), length(ub))
    out <- numeric(len)
    for (i in 1:len) {
        x <- ua[((i - 1) %% length(ua)) + 1]; y <- ub[((i - 1) %% length(ub)) + 1]
        if (is.na(x) || is.na(y)) { out[i] <- NA_real_; next }
        acc <- 0
        for (bit in 0:31) {
            ba <- floor(x / 2^bit) %% 2
            bb <- floor(y / 2^bit) %% 2
            if (ba != bb) acc <- acc + 2^bit
        }
        out[i] <- acc
    }
    .bitw_signed(out)
}
bitwShiftL <- function(a, n) {
    u <- .bitw_unsigned(a)
    out <- ifelse(is.na(u) | is.na(n) | n < 0 | n > 31, NA_real_, (u * 2^n) %% 4294967296)
    .bitw_signed(out)
}
bitwShiftR <- function(a, n) {
    u <- .bitw_unsigned(a)
    out <- ifelse(is.na(u) | is.na(n) | n < 0 | n > 31, NA_real_, floor(u / 2^ifelse(n > 31, 31, n)))
    .bitw_signed(out)
}
