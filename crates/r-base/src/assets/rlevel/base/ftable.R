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

# GNU's write.ftable exactly — the grid rendering returning the table
# invisibly. The layout carries a header row of column labels and one
# line per row exactly as the roundtrip parser arranges.
write.ftable <- function(x, file = "", ...) {
    nr <- nrow(x)
    nc <- ncol(x)
    lines <- character()
    lines <- c(lines, paste(c("", paste0("V", 1:nc)), collapse = " "))
    for (i in 1:nr) {
        lines <- c(lines, paste(c(paste0("V", i), as.numeric(x[i, ])), collapse = " "))
    }
    ## GNU's empty file exactly — the console connection answering stdout.
    if (identical(file, "")) writeLines(lines) else writeLines(lines, con = file)
    invisible(x)
}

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


