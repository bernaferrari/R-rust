# GNU's replications exactly as the balance-checking arrangement arranges.
replications <- function(formula, data = NULL, na.action) {
    if (missing(data) && inherits(formula, "data.frame")) {
        data <- formula
        formula <- ~.
    }
    if (!inherits(formula, "terms")) {
        formula <- as.formula(formula)
        if (length(formula) < 3L) {
            f <- y ~ x
            f[[3L]] <- formula[[2L]]
            formula <- f
        }
        formula <- terms(formula, data = data)
    }
    f <- attr(formula, "factors")
    o <- attr(formula, "order")
    labels <- attr(formula, "term.labels")
    vars <- as.character(attr(formula, "variables"))[-1L]
    if (is.null(data)) {
        v <- c(quote(data.frame), attr(formula, "variables"))
        data <- eval(as.call(v), parent.frame())
    }
    if (missing(na.action)) {
        naa <- getOption("na.action")
        na.action <- if (!is.null(naa)) match.fun(naa) else na.fail
    }
    data <- na.action(data)
    class(data) <- NULL
    n <- length(o)
    z <- setNames(vector("list", n), labels)
    dummy <- numeric(length(data[[1]]))
    data <- lapply(data, function(x) if (is.character(x)) as.factor(x) else x)
    notfactor <- !vapply(data, inherits, NA, "factor")
    balance <- TRUE
    for (i in seq_len(n)) {
        l <- labels[i]
        if (o[i] < 1 || startsWith(l, "Error")) {
            z[[l]] <- NULL
            next
        }
        select <- vars[f[, i] > 0]
        if (any(nn <- notfactor[select])) {
            next
        }
        if (length(select))
            tble <- tapply(dummy, unclass(data[select]), length)
        nrep <- unique(as.vector(tble))
        if (length(nrep) > 1L) {
            balance <- FALSE
            tble[is.na(tble)] <- 0
            z[[l]] <- tble
        }
        else z[[l]] <- as.vector(nrep)
    }
    if (balance)
        unlist(z)
    else z
}

