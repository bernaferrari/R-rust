## GNU's contrast lattice exactly — .Diag answering the dimnamed identity
## exactly as the contrast arrangements consume.
.Diag <- function(levels, sparse = FALSE) {
    n <- length(levels)
    d <- diag(n)
    rownames(d) <- levels
    colnames(d) <- levels
    d
}

## GNU's contr.treatment verbatim exactly as stats arranges.
contr.treatment <- function(n, base = 1, contrasts = TRUE, sparse = FALSE) {
    if (is.numeric(n) && length(n) == 1) {
        if (n > 1)
            levels <- as.character(seq_len(n))
        else stop("not enough degrees of freedom to define contrasts")
    } else {
        levels <- as.character(n)
        n <- length(n)
    }
    contr <- .Diag(levels, sparse = sparse)
    if (contrasts) {
        if (n < 2)
            stop(gettextf("contrasts not defined for %d degrees of freedom",
                n - 1), domain = NA)
        if (base < 1 || base > n)
            stop("baseline group number out of range")
        contr <- contr[, -base, drop = FALSE]
    }
    contr
}

## GNU's contr.sum exactly — the sum-to-zero arrangement.
contr.sum <- function(n, contrasts = TRUE, sparse = FALSE) {
    if (is.numeric(n) && length(n) == 1) {
        if (n > 1)
            levels <- as.character(seq_len(n))
        else stop("not enough degrees of freedom to define contrasts")
    } else {
        levels <- as.character(n)
        n <- length(n)
    }
    contr <- .Diag(levels, sparse = sparse)
    if (contrasts) {
        if (n < 2)
            stop(gettextf("contrasts not defined for %d degrees of freedom",
                n - 1), domain = NA)
        contr <- contr[, -n, drop = FALSE]
        contr[n, ] <- -1
        colnames(contr) <- NULL
    }
    contr
}

## GNU's contr.helmert exactly — the orthogonal arrangement.
contr.helmert <- function(n, contrasts = TRUE, sparse = FALSE) {
    if (is.numeric(n) && length(n) == 1) {
        if (n > 1)
            levels <- as.character(seq_len(n))
        else stop("not enough degrees of freedom to define contrasts")
    } else {
        levels <- as.character(n)
        n <- length(n)
    }
    contr <- matrix(0, nrow = n, ncol = n - 1)
    for (j in seq_len(n - 1)) {
        contr[1:j, j] <- -1
        contr[j + 1, j] <- j
    }
    if (!contrasts)
        contr <- .Diag(levels, sparse = sparse)
    else {
        rownames(contr) <- levels
        colnames(contr) <- NULL
    }
    contr
}

## GNU's contrasts extraction exactly — the option lattice reading the
## unordered/ordered arrangement exactly as stats arranges.
contrasts <- function(x, contrasts = TRUE, sparse = FALSE) {
    if (is.logical(x))
        x <- factor(x, levels = c(FALSE, TRUE))
    if (!is.factor(x))
        stop("contrasts apply only to factors")
    if (!contrasts)
        return(.Diag(levels(x), sparse = sparse))
    ctr <- attr(x, "contrasts")
    if ((NL <- is.null(ctr)) || is.character(ctr)) {
        if (NL) {
            oc <- getOption("contrasts")
            ctr <- if (!is.null(oc)) oc[[if (is.ordered(x)) 2 else 1]]
                else "contr.treatment"
        }
        ctrfn <- get(ctr, mode = "function", envir = parent.frame())
        ctr <- ctrfn(levels(x), contrasts = contrasts)
    }
    ctr
}

## GNU's contrasts replacement verbatim exactly as stats arranges.
`contrasts<-` <- function(x, value, ...) {
    if (is.logical(x))
        x <- factor(x, levels = c(FALSE, TRUE))
    if (!is.factor(x))
        stop("contrasts apply only to factors")
    if (nlevels(x) < 2)
        stop("contrasts can be applied only to factors with 2 or more levels")
    if (is.function(value))
        value <- value(levels(x))
    if (is.numeric(value)) {
        value <- as.matrix(value)
        nlevs <- nlevels(x)
        if (nrow(value) != nlevs)
            stop("wrong number of contrast matrix rows")
        n1 <- nlevs - 1
        nc <- ncol(value)
        rownames(value) <- levels(x)
        if (nc < n1) {
            cm <- qr(cbind(1, value))
            if (cm$rank != nc + 1)
                stop("singular contrast matrix")
            cm <- qr.qy(cm, diag(nlevs))[, 2:nlevs]
            cm[, 1:nc] <- value
            dimnames(cm) <- list(levels(x), NULL)
            if (!is.null(nmcol <- dimnames(value)[[2]]))
                dimnames(cm)[[2]] <- c(nmcol, rep.int("", n1 - nc))
        } else cm <- value[, 1:n1, drop = FALSE]
    } else if (is.character(value)) {
        cm <- value
    } else if (is.null(value)) {
        cm <- NULL
    } else stop("numeric contrasts or contrast name expected")
    attr(x, "contrasts") <- cm
    x
}

