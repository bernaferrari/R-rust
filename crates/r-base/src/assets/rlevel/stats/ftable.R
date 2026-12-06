# GNU's ftable exactly — the flat table arrangement pivoting the array
# dimensions into the row/column lattice exactly as ftable.default
# arranges: vector inputs tabulate through the table lattice, the
# dimensions collapsing into the row/column margin arrangement.
ftable <- function(x, ...) UseMethod("ftable")

ftable.default <- function(...) {
    args <- list(...)
    if (length(args) == 0) stop("nothing to tabulate")
    x <- args[[1]]
    arr2 <- is.array(x) && length(dim(x)) > 1
    if (inherits(x, "ftable") || arr2) {
        x <- as.table(x)
    } else {
        x <- table(args[[1]])
    }
    dn <- dimnames(x)
    # GNU's naming lattice exactly — the dimnames answer the argument
    # expressions exactly as list.names deparses them; the call lattice
    # carries the expressions exactly as the promise arrangement does.
    if (!arr2) {
        mc <- match.call(expand.dots = TRUE)
        argnames <- character()
        for (i in 2:length(mc)) argnames <- c(argnames, deparse(mc[[i]]))
        if (length(argnames) >= length(dn) && length(dn) > 0) {
            names(dn) <- argnames[seq_len(length(dn))]
            dimnames(x) <- dn
        }
    }
    dx <- dim(x)
    n <- length(dx)
    i <- 1:n
    row.vars <- seq_len(n - 1)
    col.vars <- n
    dim(x) <- c(prod(dx[row.vars]), prod(dx[col.vars]))
    rv <- dn[row.vars]
    cv <- dn[col.vars]
    # GNU's attribute ordering exactly — dim leading, class and the
    # variable lattices following exactly as the flat table arranges.
    at <- attributes(x)
    at$dimnames <- NULL
    at$row.vars <- NULL
    at$col.vars <- NULL
    attributes(x) <- NULL
    attr(x, "dim") <- c(prod(dx[row.vars]), prod(dx[col.vars]))
    class(x) <- "ftable"
    attr(x, "row.vars") <- rv
    attr(x, "col.vars") <- cv
    x
}

ftable.table <- function(x, ...) ftable.default(x, ...)

# GNU's format.ftable exactly as stats arranges — the label lattice
# constructing row/column scaffolds through the compactness lattice,
# the DATA block combining header labels with the formatted payload.
format.ftable <-
    function(x, quote=TRUE, digits=getOption("digits"),
             method=c("non.compact", "row.compact", "col.compact", "compact"),
             lsep = " | ",
             justify = c("left", "right"), ...)
{
    if(!inherits(x, "ftable"))
        stop("'x' must be an \"ftable\" object")
    charQuote <- function(s) if(quote && length(s)) paste0("\"", s, "\"") else s
    makeLabels <- function(lst) {
        lens <- lengths(lst)
        cplensU <- c(1, cumprod(lens))
        cplensD <- rev(c(1, cumprod(rev(lens))))
        y <- NULL
        for (i in rev(seq_along(lst))) {
            ind <- 1 + seq.int(from = 0, to = lens[i] - 1) * cplensD[i + 1L]
            tmp <- character(length = cplensD[i])
            tmp[ind] <- charQuote(lst[[i]])
            y <- cbind(rep(tmp, times = cplensU[i]), y)
        }
        y
    }
    makeNames <- function(x) names(x) %||% rep_len("", length(x))

    l.xrv <- length(xrv <- attr(x, "row.vars"))
    l.xcv <- length(xcv <- attr(x, "col.vars"))
    method <- match.arg(method)
    ## deal with 'extreme' layouts (no col.vars, no row.vars)
    if(l.xrv == 0) {
        if(method=="col.compact")
            method <- "non.compact" # already produces a 'col.compact' version
        else if (method=="compact")
            method <- "row.compact" # only need to 'row.compact'ify
    }
    if(l.xcv == 0) {
        if(method=="row.compact")
            method <- "non.compact" # already produces a 'row.compact' version
        else if (method=="compact")
            method <- "col.compact" # only need to 'col.compact'ify
    }
    LABS <-
    switch(method,
           "non.compact" =         # current default
       {
           cbind(rbind(matrix("", nrow = length(xcv), ncol = length(xrv)),
                       charQuote(makeNames(xrv)),
                       makeLabels(xrv)),
                 c(charQuote(makeNames(xcv)),
                   rep("", times = nrow(x) + 1)))
       },
           "row.compact" =         # row-compact version
       {
           cbind(rbind(matrix("", nrow = length(xcv)-1, ncol = length(xrv)),
                       charQuote(makeNames(xrv)),
                       makeLabels(xrv)),
                 c(charQuote(makeNames(xcv)),
                   rep("", times = nrow(x))))
       },
           "col.compact" =         # column-compact version
       {
           cbind(rbind(cbind(matrix("", nrow = length(xcv), ncol = length(xrv)-1),
                             charQuote(makeNames(xcv))),
                       charQuote(makeNames(xrv)),
                       makeLabels(xrv)))
       },
           "compact" =             # fully compact version
       {
           xrv.nms <- makeNames(xrv)
           xcv.nms <- makeNames(xcv)
           mat <- cbind(rbind(cbind(matrix("", nrow = l.xcv-1, ncol = l.xrv-1),
                                    charQuote(makeNames(xcv[-l.xcv]))),
                              charQuote(xrv.nms),
                              makeLabels(xrv)))
           mat[l.xcv, l.xrv] <- paste(tail(xrv.nms, 1),
                                      tail(xcv.nms, 1), sep = lsep)
           mat
       },
           stop("wrong method"))
    DATA <- rbind(if(length(xcv)) t(makeLabels(xcv)),
                  if(method %in% c("non.compact", "col.compact"))
                        rep("", times = ncol(x)),
                  format(unclass(x), digits = digits, ...))
    cbind(apply(LABS, 2L, format, justify = justify[[1]]),
          apply(DATA, 2L, format, justify = justify[[min(2, length(justify))]]))
}

# GNU's write.ftable exactly — the transposed emission row by row, the
# separator lattice arranging one sep between fields and the newline last.
write.ftable <- function(x, file = "", quote = TRUE, append = FALSE,
                         digits = getOption("digits"), sep = " ", ...)
{
    r <- format.ftable(x, quote = quote, digits = digits, ...)
    cat(t(r), file = file, append = append,
        sep = c(rep(sep, ncol(r) - 1L), "\n"))
    invisible(x)
}

print.ftable <- function(x, digits = getOption("digits"), ...)
    write.ftable(x, quote = FALSE, digits = digits, ...)

# GNU's read.ftable exactly — the grid parse reconstructing the table in
# column-major order.
read.ftable <- function(file, ...) {
    lines <- readLines(file)
    if (length(lines) < 2) stop("empty ftable file")
    rows <- lines[2:length(lines)]
    fields <- strsplit(trimws(rows), "\\s+")
    nc <- length(fields[[1]]) - 1
    nr <- length(fields)
    vals <- numeric()
    for (j in 1:nc) {
        for (i in 1:nr) {
            vals <- c(vals, as.numeric(fields[[i]][j + 1]))
        }
    }
    ftable(array(vals, dim = c(nr, nc)))
}
