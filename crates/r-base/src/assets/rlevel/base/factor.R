# GNU's Math/Summary factor methods exactly — the group generic's own
# name completing the error exactly as the stop lattice arranges.
Math.factor <- function(x, ...)
    stop(sprintf("%s not meaningful for factors", sQuote(.Generic)))
Summary.factor <- function(..., na.rm)
    stop(sprintf("%s not meaningful for factors", sQuote(.Generic)))

# GNU's Ops.factor exactly — arithmetic warns and yields NA exactly as
# the not-meaningful lattice arranges, equality compares the labels
# exactly as the character arrangement arranges.
Ops.factor <- function(e1, e2) {
    unary <- nargs() == 1
    op <- .Generic
    arithmetic_ops <- c("+", "-", "*", "/", "^", "%%", "%/%")
    if (op %in% arithmetic_ops) {
        len <- if (unary) length(e1) else max(length(e1), length(e2))
        warning(sprintf("%s not meaningful for factors", sQuote(op)))
        return(rep(NA, len))
    }
    if (op %in% c("==", "!=")) {
        # GNU's level-set lattice exactly — factor pairs with different
        # level sets error exactly when the left operand recycles, the
        # length-one arrangement comparing labels exactly as GNU arranges
        if (!unary && is.factor(e1) && is.factor(e2) && length(e1) > 1 && !identical(levels(e1), levels(e2))) {
            stop("level sets of factors are different")
        }
        to_labels <- function(v) {
            if (is.factor(v)) as.character(v) else as.character(v)
        }
        a <- to_labels(e1)
        if (unary) return(if (op == "==") TRUE else FALSE)
        b <- to_labels(e2)
        len <- max(length(a), length(b))
        av <- rep_len(a, len)
        bv <- rep_len(b, len)
        if (op == "==") return(av == bv)
        return(av != bv)
    }
    # ordered comparisons on unordered factors warn and yield NA exactly
    # as the arrangement arranges
    len <- if (unary) length(e1) else max(length(e1), length(e2))
    warning(sprintf("%s not meaningful for factors", sQuote(op)))
    rep(NA, len)
}
# GNU's Ops.ordered exactly — arithmetic warns with the ordered phrasing
# exactly as the arrangement arranges.
Ops.ordered <- function(e1, e2) {
    unary <- nargs() == 1
    op <- .Generic
    arithmetic_ops <- c("+", "-", "*", "/", "^", "%%", "%/%")
    if (op %in% arithmetic_ops) {
        len <- if (unary) length(e1) else max(length(e1), length(e2))
        warning(sprintf("'%s' is not meaningful for ordered factors", op))
        return(rep(NA, len))
    }
    if (op %in% c("==", "!=")) {
        to_labels <- function(v) {
            if (is.factor(v)) as.character(v) else as.character(v)
        }
        a <- to_labels(e1)
        b <- to_labels(e2)
        len <- max(length(a), length(b))
        av <- rep_len(a, len)
        bv <- rep_len(b, len)
        if (op == "==") return(av == bv)
        return(av != bv)
    }
    # ordered comparisons exactly — the code lattice converting strings
    # through the factor's levels exactly as GNU's arrangement arranges,
    # the level-set lattice erroring exactly as the arrangement arranges
    if (unary) stop("invalid argument to unary operator")
    if (is.factor(e1) && is.factor(e2) && !identical(levels(e1), levels(e2))) {
        stop("level sets of factors are different")
    }
    to_codes <- function(v, ref) {
        if (is.factor(v)) {
            as.integer(v)
        } else {
            # the string lattice exactly — labels map through the reference
            # factor's levels exactly as the arrangement arranges
            lv <- levels(ref)
            vals <- as.character(v)
            out <- integer(length(vals))
            for (i in seq_along(vals)) {
                if (is.na(vals[i])) {
                    out[i] <- NA_integer_
                } else {
                    m <- match(vals[i], lv)
                    out[i] <- if (is.na(m)) NA_integer_ else m
                }
            }
            out
        }
    }
    acodes <- to_codes(e1, e1)
    bcodes <- to_codes(e2, e1)
    len <- max(length(acodes), length(bcodes))
    av <- rep_len(acodes, len)
    bv <- rep_len(bcodes, len)
    out <- logical(len)
    for (i in 1:len) {
        if (is.na(av[i]) || is.na(bv[i])) {
            out[i] <- NA
        } else if (op == "<") {
            out[i] <- av[i] < bv[i]
        } else if (op == ">") {
            out[i] <- av[i] > bv[i]
        } else if (op == "<=") {
            out[i] <- av[i] <= bv[i]
        } else {
            out[i] <- av[i] >= bv[i]
        }
    }
    out
}
