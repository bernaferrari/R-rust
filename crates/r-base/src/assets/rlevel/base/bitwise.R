# GNU's bitwise lattice exactly — two's complement arithmetic over the
# unsigned 32-bit reading, NA propagating through every operation. The
# pure-R port keeps the public bitw* surface while the .Internal backing
# lattice is outside the rehomed runtime.
.bitw_prepare_binary <- function(a, b, opname) {
    if (is.double(a)) a <- as.integer(a)
    if (is.double(b)) b <- as.integer(b)
    if (typeof(a) != typeof(b))
        stop("'a' and 'b' must have the same type")
    if (!is.integer(a))
        stop(paste0("unimplemented type '", typeof(a), "' in '", opname, "'"))
    list(a, b)
}

.bitw_unsigned_values <- function(v) {
    out <- numeric(length(v))
    for (i in seq_along(v)) {
        x <- v[i]
        out[i] <- if (is.na(x)) NA_real_ else if (x < 0) as.numeric(x) + 4294967296 else as.numeric(x)
    }
    out
}

.bitw_signed_values <- function(u) {
    out <- integer(length(u))
    for (i in seq_along(u)) {
        x <- u[i]
        out[i] <- if (is.na(x)) NA_integer_ else as.integer(if (x >= 2147483648) x - 4294967296 else x)
    }
    out
}

.bitw_binary <- function(a, b, opname, operation) {
    operands <- .bitw_prepare_binary(a, b, opname)
    ua <- .bitw_unsigned_values(operands[[1L]])
    ub <- .bitw_unsigned_values(operands[[2L]])
    la <- length(ua)
    lb <- length(ub)
    if (la == 0L || lb == 0L) return(integer(0))
    len <- max(la, lb)
    out <- numeric(len)
    for (i in seq_len(len)) {
        x <- ua[((i - 1L) %% la) + 1L]
        y <- ub[((i - 1L) %% lb) + 1L]
        if (is.na(x) || is.na(y)) {
            out[i] <- NA_real_
            next
        }
        acc <- 0
        for (bit in 0:31) {
            ba <- floor(x / 2^bit) %% 2
            bb <- floor(y / 2^bit) %% 2
            keep <- if (operation == "and") {
                ba == 1 && bb == 1
            } else if (operation == "or") {
                ba == 1 || bb == 1
            } else {
                ba != bb
            }
            if (keep) acc <- acc + 2^bit
        }
        out[i] <- acc
    }
    .bitw_signed_values(out)
}

bitwAnd <- function(a, b) .bitw_binary(a, b, "bitwAnd", "and")

bitwOr <- function(a, b) .bitw_binary(a, b, "bitwOr", "or")

bitwXor <- function(a, b) .bitw_binary(a, b, "bitwXor", "xor")

bitwNot <- function(a) {
    if (is.double(a)) a <- as.integer(a)
    if (!is.integer(a))
        stop(paste0("unimplemented type '", typeof(a), "' in 'bitwNot'"))
    if (length(a) == 0L) return(integer(0))
    u <- .bitw_unsigned_values(a)
    out <- numeric(length(u))
    for (i in seq_along(u)) {
        out[i] <- if (is.na(u[i])) NA_real_ else 4294967295 - u[i]
    }
    .bitw_signed_values(out)
}

.bitw_prepare_shift <- function(a, n, opname) {
    if (is.double(a)) a <- as.integer(a)
    if (!is.integer(n)) n <- as.integer(n)
    if (typeof(a) != typeof(n))
        stop("'a' and 'b' must have the same type")
    if (!is.integer(a))
        stop(paste0("unimplemented type '", typeof(a), "' in '", opname, "'"))
    list(a, n)
}

bitwShiftL <- function(a, n) {
    operands <- .bitw_prepare_shift(a, n, "bitShiftL")
    u <- .bitw_unsigned_values(operands[[1L]])
    shifts <- operands[[2L]]
    la <- length(u)
    ln <- length(shifts)
    if (la == 0L || ln == 0L) return(integer(0))
    len <- max(la, ln)
    out <- numeric(len)
    for (i in seq_len(len)) {
        x <- u[((i - 1L) %% la) + 1L]
        shift <- shifts[((i - 1L) %% ln) + 1L]
        if (is.na(x) || is.na(shift) || shift < 0L || shift > 31L) {
            out[i] <- NA_real_
        } else {
            ## Only the low bits surviving the shift matter; discarding the
            ## shifted-out bits before multiplying keeps every significand
            ## exact in double precision.
            keepbits <- 32 - shift
            out[i] <- (x %% 2^keepbits) * 2^shift
        }
    }
    .bitw_signed_values(out)
}

bitwShiftR <- function(a, n) {
    operands <- .bitw_prepare_shift(a, n, "bitShiftR")
    u <- .bitw_unsigned_values(operands[[1L]])
    shifts <- operands[[2L]]
    la <- length(u)
    ln <- length(shifts)
    if (la == 0L || ln == 0L) return(integer(0))
    len <- max(la, ln)
    out <- numeric(len)
    for (i in seq_len(len)) {
        x <- u[((i - 1L) %% la) + 1L]
        shift <- shifts[((i - 1L) %% ln) + 1L]
        if (is.na(x) || is.na(shift) || shift < 0L || shift > 31L) {
            out[i] <- NA_real_
        } else {
            ## GNU shifts the unsigned reading here: negative inputs move
            ## toward zero rather than sign-extending.
            out[i] <- floor(x / 2^shift)
        }
    }
    .bitw_signed_values(out)
}
