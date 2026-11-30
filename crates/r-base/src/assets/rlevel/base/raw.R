# GNU's bit lattice exactly — little-endian bit arrangements exactly as
# the pack arrangements order them.
intToBits <- function(x) {
    out <- raw(32 * length(x))
    for (j in seq_along(x)) {
        v <- x[j]
        # GNU's arrangement exactly — NA_integer_ carries the INT_MIN bit
        # pattern exactly as the constant arrangement arranges.
        u <- if (is.na(v)) 2147483648 else as.numeric(if (v < 0) v + 4294967296 else v)
        for (b in 0:31) {
            if (floor(u / 2^b) %% 2 == 1) out[(j - 1) * 32 + b + 1] <- as.raw(1)
        }
    }
    out
}
rawToBits <- function(x) {
    out <- raw(8 * length(x))
    for (j in seq_along(x)) {
        v <- as.integer(x[j])
        for (b in 0:7) {
            if (floor(v / 2^b) %% 2 == 1) out[(j - 1) * 8 + b + 1] <- as.raw(1)
        }
    }
    out
}
numToBits <- function(x) {
    out <- raw(64 * length(x))
    for (j in seq_along(x)) {
        v <- x[j]
        bits <- 0
        # extract the IEEE bit pattern through the sign exponent mantissa
        # decomposition exactly as the binary64 arrangement arranges
        sgn <- if (v < 0 || (v == 0 && 1 / v < 0)) 1 else 0
        av <- abs(v)
        if (is.na(av)) {
            bitpat <- rep(1, 64)
        } else if (av == 0) {
            bitpat <- rep(0, 64)
        } else if (is.infinite(av)) {
            bitpat <- c(rep(0, 52), rep(1, 11), sgn)
        } else {
            e <- floor(log2(av))
            frac <- av / 2^e
            if (frac >= 2) { frac <- frac / 2; e <- e + 1 }
            if (frac < 1) { frac <- frac * 2; e <- e - 1 }
            mant <- frac - 1
            mantissa_bits <- rep(0, 52)
            for (b in 1:52) {
                mant <- mant * 2
                if (mant >= 1) { mantissa_bits[b] <- 1; mant <- mant - 1 }
            }
            expo <- e + 1023
            exp_bits <- rep(0, 11)
            for (b in 1:11) {
                exp_bits[12 - b] <- expo %% 2
                expo <- expo %/% 2
            }
            bitpat <- c(rev(mantissa_bits), rev(exp_bits), sgn)
        }
        if (!exists("bitpat") || length(bitpat) != 64) bitpat <- c(rep(0, 52), rep(0, 11), sgn)
        for (b in 1:64) {
            if (bitpat[b] == 1) out[(j - 1) * 64 + b] <- as.raw(1)
        }
        rm(bitpat)
    }
    out
}
numToInts <- function(x) {
    bits <- numToBits(x)
    out <- numeric(2 * length(x))
    for (j in seq_along(x)) {
        # GNU's arrangement exactly — the low word first exactly as the
        # little-endian bit positions arrange, signedness wrapping.
        lo <- 0; hi <- 0
        for (b in 1:32) {
            if (as.integer(bits[(j - 1) * 64 + b]) == 1) lo <- lo + 2^(b - 1)
        }
        for (b in 33:64) {
            if (as.integer(bits[(j - 1) * 64 + b]) == 1) hi <- hi + 2^(b - 33)
        }
        out[2 * j - 1] <- if (lo >= 2147483648) lo - 4294967296 else lo
        out[2 * j] <- if (hi >= 2147483648) hi - 4294967296 else hi
    }
    as.integer(out)
}
packBits <- function(x, type = c("raw", "integer", "double")) {
    type <- match.arg(type)
    x <- as.integer(x)
    if (type == "raw") {
        n <- length(x) %/% 8
        out <- raw(n)
        for (j in 1:n) {
            v <- 0
            for (b in 0:7) {
                if (x[(j - 1) * 8 + b + 1] == 1) v <- v + 2^b
            }
            out[j] <- as.raw(v)
        }
        return(out)
    }
    if (type == "integer") {
        n <- length(x) %/% 32
        out <- integer(n)
        for (j in 1:n) {
            v <- 0
            for (b in 0:30) {
                if (x[(j - 1) * 32 + b + 1] == 1) v <- v + 2^b
            }
            if (x[(j - 1) * 32 + 32] == 1) v <- v - 2^31
            out[j] <- as.integer(v)
        }
        return(out)
    }
    # double: reconstruct through the bit pattern arrangement
    n <- length(x) %/% 64
    out <- numeric(n)
    for (j in 1:n) {
        mantissa <- 0
        for (b in 1:52) {
            # GNU's arrangement exactly — position one carries the least
            # significant mantissa bit exactly as the bit lattice arranges.
            if (x[(j - 1) * 64 + b] == 1) mantissa <- mantissa + 2^(-(53 - b))
        }
        expo <- 0
        for (b in 53:63) {
            if (x[(j - 1) * 64 + b] == 1) expo <- expo + 2^(b - 53)
        }
        sgn <- if (x[(j - 1) * 64 + 64] == 1) -1 else 1
        if (expo == 0) {
            out[j] <- sgn * mantissa * 2^(-1022)
        } else if (expo == 2047) {
            out[j] <- if (mantissa == 0) sgn * Inf else NaN
        } else {
            out[j] <- sgn * (1 + mantissa) * 2^(expo - 1023)
        }
    }
    out
}
rawShift <- function(x, n) {
    v <- as.integer(x)
    out <- if (n >= 0) (v * 2^n) %% 256 else floor(v / 2^(-n))
    as.raw(out %% 256)
}

## GNU verbatim from src/library/base/R/raw.R.
charToRaw <- function(x) .Internal(charToRaw(x))
rawToChar <- function(x, multiple=FALSE) .Internal(rawToChar(x, multiple))
