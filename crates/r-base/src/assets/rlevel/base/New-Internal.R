factorial <- function(x) gamma(x + 1)
lfactorial <- function(x) lgamma(x + 1)

encodeString <- function(x, width = 0, quote = "", na.encode = TRUE,
                         justify = c("left", "right", "centre", "none")) {
    justify <- match.arg(justify)
    nms <- names(x)
    x <- as.character(x)
    if (length(quote) != 1L) stop("invalid 'quote' value")
    if (is.na(quote)) quote <- "N"
    if (nchar(quote, type = "bytes") > 1L)
        warning("only the first character of 'quote' will be used")
    if (length(width) != 1L || (!is.na(width) && width < 0))
        stop("invalid 'width' value")

    fields <- .Internal(rportEncodeStringFields(x, quote))
    out <- fields[[1L]]
    sizes <- fields[[2L]]
    present <- if (na.encode) rep(TRUE, length(x)) else !is.na(x)
    out[!present] <- NA_character_
    if (is.na(width)) width <- max(c(0L, fields[[3L]][present]))
    if (justify != "none" && width > 0L) {
        for (i in which(present & sizes < width)) {
            pad <- width - sizes[i]
            left <- switch(justify, right = pad, centre = pad %/% 2L, 0L)
            out[i] <- paste0(strrep(" ", left), out[i], strrep(" ", pad - left))
        }
    }
    if (!is.null(nms)) names(out) <- nms
    out
}

## GNU verbatim from src/library/base/R/New-Internal.R — thin .Internal
## wrappers whose closures carry GNU's exact argument matching.
commandArgs <- function(trailingOnly = FALSE) {
    args <- .Internal(commandArgs())
    if(trailingOnly) {
        m <- match("--args", args, 0L)
        if(m) args[-seq_len(m)] else character()
    } else args
}

atan2 <- function(y, x) .Internal(atan2(y, x))
Cstack_info <- function() .Internal(Cstack_info())

.row <- function(dim) {
    d <- as.integer(dim)
    if (length(d) != 2L || any(is.na(d)) || any(d < 0L))
        stop("a matrix-like object is required as argument to 'row'")
    matrix(rep(seq_len(d[1L]), times = d[2L]), nrow = d[1L], ncol = d[2L])
}

.col <- function(dim) {
    d <- as.integer(dim)
    if (length(d) != 2L || any(is.na(d)) || any(d < 0L))
        stop("a matrix-like object is required as argument to 'col'")
    matrix(rep(seq_len(d[2L]), each = d[1L]), nrow = d[1L], ncol = d[2L])
}

.NotYetUsed <- function(arg, error = TRUE) {
    msg <- gettextf("argument '%s' is not used (yet)", arg)
    if (error) stop(msg, domain = NA, call. = FALSE)
    else warning(msg, domain = NA, call. = FALSE)
}

.NotYetImplemented <- function()
    stop(gettextf("'%s' is not implemented yet", as.character(sys.call(sys.parent()))[1L]),
         call. = FALSE, domain = NA)

do.call <- function(what, args, quote = FALSE, envir = parent.frame())
{
    if (!is.list(args))
	stop("second argument must be a list")
    if (quote)
	args <- lapply(args, enquote)
    .Internal(do.call(what, args, envir))
}

format.info <- function(x, digits = NULL, nsmall = 0L)
    .Internal(format.info(x, digits, nsmall))

gc <- function(verbose = getOption("verbose"),	reset=FALSE, full=TRUE)
{
    res <- .Internal(gc(verbose, reset, full))
    res <- matrix(res, 2L, 7L,
		  dimnames = list(c("Ncells","Vcells"),
		  c("used", "(Mb)", "gc trigger", "(Mb)",
		    "limit (Mb)", "max used", "(Mb)")))
    if(all(is.na(res[, 5L]))) res[, -5L] else res
}


lengths <- function(x, use.names=TRUE) .Internal(lengths(x, use.names))

assign <-
    function (x, value, pos = -1, envir = as.environment(pos),
              inherits = FALSE, immediate = TRUE)
    .Internal(assign(x, value, envir, inherits))

## do_list2env in ../../../main/envir.c
list2env <- function(x, envir = NULL, parent = parent.frame(),
		     hash = (length(x) > 100), size = max(29L, length(x)))
{
    if (is.null(envir)) envir <- new.env(hash=hash, parent=parent, size=size)
    .Internal(list2env(x, envir))
}

## GNU verbatim from src/library/base/R/unlist.R — the closure owns the
## recursive-control validation and the factor-collapsing lattice.
unlist <- function(x, recursive=TRUE, use.names=TRUE)
{
    ## for better error messages (islistfactor is not viisble)
    if(is.function(recursive) || length(recursive) != 1L)
        stop("'recursive' must be a length-1 vector")
    if(is.na(recursive)) stop("'recursive' is NA")
    if(.Internal(islistfactor(x, recursive))) {
        URapply <-
            if(recursive) # use rapply()
                 function(x, Fn) .Internal(unlist(rapply(x, Fn, how="list"), recursive, FALSE))
            else function(x, Fn) .Internal(unlist(lapply(x, Fn),             recursive, FALSE))
        lv <- unique(URapply(x, levels))
        nm <- if(use.names) names(.Internal(unlist(x, recursive, use.names)))
        res <- match(URapply(x, as.character), lv)
        ## we cannot make this ordered as level set may have been changed
        structure(res, levels=lv, names=nm, class="factor")
    } else .Internal(unlist(x, recursive, use.names))
}

## GNU verbatim from src/library/base/R/New-Internal.R.
nchar <- function(x, type = "chars", allowNA = FALSE, keepNA = NA)
    .Internal(nchar(x, type, allowNA, keepNA))

## GNU verbatim from src/library/base/R/New-Internal.R.
sprintf <- function(fmt, ...) .Internal(sprintf(fmt, ...))

## GNU verbatim from src/library/base/R/paste.R.
paste <- function (..., sep = " ", collapse = NULL, recycle0=FALSE)
    .Internal(paste(list(...), sep, collapse, recycle0))
paste0 <- function(..., collapse = NULL, recycle0=FALSE)
    .Internal(paste0(list(...), collapse, recycle0))

## GNU verbatim from src/library/base/R/connections.R — the standard
## terminal constructors and connection closures carrying GNU's exact
## argument matching around the internal entries.
stdin <- function() .Internal(stdin())
stdout <- function() .Internal(stdout())
stderr <- function() .Internal(stderr())

readLines <- function(con = stdin(), n = -1L, ok = TRUE, warn = TRUE,
                      encoding = "unknown", skipNul = FALSE)
{
    if(is.character(con)) {
        con <- file(con, "r")
        on.exit(close(con))
    }
    .Internal(readLines(con, n, ok, warn, encoding, skipNul))
}

writeLines <- function(text, con = stdout(), sep = "\n", useBytes = FALSE)
{
    if(!is.character(text))
        stop("can only write character objects")
    if(is.character(con)) {
        con <- file(con, "w")
        on.exit(close(con))
    }
    .Internal(writeLines(text, con, sep, useBytes))
}

isOpen <- function(con, rw = "")
{
    rw <- pmatch(rw, c("read", "write"), 0L)
    .Internal(isOpen(con, rw))
}

open <- function(con, ...)
    UseMethod("open")

open.connection <- function(con, open = "r", blocking = TRUE, ...)
    invisible(.Internal(open(con, open, blocking)))

pushBack <- function(data, connection, newLine = TRUE,
                     encoding = c("", "bytes", "UTF-8"))
    invisible(.Internal(pushBack(data, connection, newLine, match.arg(encoding))))

clearPushBack <- function(connection)
    invisible(.Internal(clearPushBack(connection)))

close <- function(con, ...)
    UseMethod("close")

close.connection <- function (con, type = "rw", ...)
    .Internal(close(con, type))

file <- function(description = "", open = "", blocking = TRUE,
                 encoding = getOption("encoding"), raw = FALSE,
                 method = getOption("url.method", "default")) {
    .Internal(file(description, open, blocking, encoding, method, raw))
}
pipe <- function(description, open = "", encoding = getOption("encoding"))
    .Internal(pipe(description, open, encoding))

## GNU base/R/connections.R compressed-file constructors.
gzfile <- function(description, open = "", encoding = getOption("encoding"),
                   compression = 6)
    .Internal(gzfile(description, open, encoding, compression))
bzfile <- function(description, open = "", encoding = getOption("encoding"),
                   compression = 9)
    .Internal(bzfile(description, open, encoding, compression))
xzfile <- function(description, open = "", encoding = getOption("encoding"),
                   compression = 6)
    .Internal(xzfile(description, open, encoding, compression))
unz <- function(description, filename, open = "",
                encoding = getOption("encoding"))
    .Internal(unz(paste(description, filename, sep = ":"), open, encoding))

.OBJSXP <- function() .Internal(rportObjSxp())

.enc2utf8_sub <- function(x) {
    if (!is.character(x) || !length(x)) return(x)
    out <- enc2utf8(x)
    bad <- !is.na(out) & !validUTF8(out)
    if (any(bad)) {
        out[bad] <- iconv(out[bad], from = "UTF-8", to = "UTF-8", sub = "byte")
    }
    out
}

## GNU verbatim from src/library/base/R/connections.R — character input is
## collapsed with newlines before compression; the internal entries receive
## GNU's positional codec integers exactly as match() arranges.
memCompress <-
    function(from, type = c("gzip", "bzip2", "xz", "zstd", "none"))
{
    if(is.character(from))
        from <- charToRaw(paste(from, collapse = "\n"))
    else if(!is.raw(from)) stop("'from' must be raw or character")
    type <- match(match.arg(type), c("none", "gzip", "bzip2", "xz", "zstd"))
    .Internal(memCompress(from, type))
}

memDecompress <-
    function(from,
             type = c("unknown", "gzip", "bzip2", "xz", "zstd", "none"),
             asChar = FALSE)
{
    type <- match(match.arg(type),
                  c("none", "gzip", "bzip2", "xz", "unknown", "zstd"))
    ans <- .Internal(memDecompress(from, type))
    if(asChar) rawToChar(ans) else ans
}

## GNU verbatim from src/library/base/R/cat.R.
cat <- function(..., file = "", sep = " ", fill = FALSE,
                labels = NULL, append = FALSE)
{
    if(is.character(file))
        if(file == "") file <- stdout()
        else if(startsWith(file, "|")) {
            file <- pipe(substring(file, 2L), "w")
            on.exit(close(file))
        } else {
            file <- file(file, ifelse(append, "a", "w"))
            on.exit(close(file))
        }
    .Internal(cat(list(...), file, sep, fill, labels, append))
}

## GNU base/R/connections.R
isSeekable <- function(con)
    .Internal(isSeekable(con))

seek <- function(con, ...)
    UseMethod("seek")

seek.connection <- function(con, where = NA, origin = "start", rw = "", ...)
{
    origin <- pmatch(origin, c("start", "current", "end"))
    rw <- pmatch(rw, c("read", "write"), 0L)
    if(is.na(origin))
        stop("'origin' must be one of 'start', 'current' or 'end'")
    .Internal(seek(con, as.double(where), origin, rw))
}

summary.connection <- function(object, ...)
    .Internal(summary.connection(object))

## GNU connections.R's introspection surface exactly.
getAllConnections <- function() .Internal(getAllConnections())

showConnections <- function(all = FALSE)
{
    gc() # to run finalizers
    set <- getAllConnections()
    if(!all) set <- set[set > 2L]
    ans <- matrix("", length(set), 7L)
    for(i in seq_along(set)) ans[i, ] <- unlist(summary.connection(set[i]))
    rownames(ans) <- set
    colnames(ans) <- c("description", "class", "mode", "text", "isopen",
                       "can read", "can write")
    if(!all) ans[ans[, 5L] == "opened", , drop = FALSE]
    else ans[, , drop = FALSE]
}

closeAllConnections <- function()
{
    if(sink.number() > 0L)
        for(i in seq_len(sink.number())) sink()
    sink(type = "message")
    gc() # to run finalizers
    set <- getAllConnections()
    set <- set[set > 2L]
    for(i in seq_along(set)) close(getConnection(set[i]))
    invisible()
}


readBin <- function(con, what, n = 1L, size = NA_integer_, signed = TRUE,
                    endian = .Platform$endian)
{
    if (!endian %in% c("big", "little", "swap"))
        stop("invalid 'endian' argument")
    if(is.character(con)) {
        con <- file(con, "rb")
        on.exit(close(con))
    }
    swap <- endian != .Platform$endian
    if(!is.character(what) || is.na(what) ||
       length(what) != 1L || ## hence length(what) == 1:
       !any(what == c("numeric", "double", "integer", "int", "logical",
	    "complex", "character", "raw")))
	what <- typeof(what)
    .Internal(readBin(con, what, n, size, signed, swap))
}

writeBin <-
    function(object, con, size = NA_integer_, endian = .Platform$endian,
             useBytes = FALSE)
{
    if (!endian %in% c("big", "little", "swap"))
        stop("invalid 'endian' argument")
    swap <- endian != .Platform$endian
    if(!is.vector(object) || mode(object) == "list")
        stop("can only write vector objects")
    if(is.character(con)) {
        con <- file(con, "wb")
        on.exit(close(con))
    }
    .Internal(writeBin(object, con, size, swap, useBytes))
}

readChar <- function(con, nchars, useBytes = FALSE)
{
    if(is.character(con)) {
        con <- file(con, "rb")
        on.exit(close(con))
    }
    .Internal(readChar(con, as.integer(nchars), useBytes))
}

writeChar <- function(object, con, nchars = nchar(object, type="chars"),
                      eos = "", useBytes = FALSE)
{
    if(!is.character(object))
        stop("can only write character objects")
    if(is.character(con)) {
        con <- file(con, "wb")
        on.exit(close(con))
    }
    .Internal(writeChar(object, con, as.integer(nchars), eos, useBytes))
}

gzcon <- function(con, level = 6, allowNonCompressed = TRUE, text = FALSE)
    .Internal(gzcon(con, level, allowNonCompressed, text))

alist <- function(...) as.list(sys.call())[-1L]

textConnection <- function(object, open = "r", local = FALSE,
                           name = deparse1(substitute(object)),
                           encoding = c("", "bytes", "UTF-8"))
{
    env <- if (local) parent.frame() else .GlobalEnv
    type <- match(match.arg(encoding), c("", "bytes", "UTF-8"))
    if(!(is.character(name) && length(name) == 1))
        stop(gettextf("'%s' must be a character string", "name"), domain = NA)
    .Internal(textConnection(name, object, open, env, type))
}

textConnectionValue <- function(con) .Internal(textConnectionValue(con))

prmatrix <-
    function (x, rowlab = dn[[1]], collab = dn[[2]],
              quote = TRUE, right = FALSE,
              na.print = NULL, ...)
{
    x <- as.matrix(x)
    dn <- dimnames(x)
    .Internal(prmatrix(x, rowlab, collab, quote, right, na.print))
}

array <-
function(data = NA, dim = length(data), dimnames = NULL)
{
    ## allow for as.vector.factor (converts to character)
    if(is.atomic(data) && !is.object(data))
        return(.Internal(array(data, dim, dimnames)))
    data <- as.vector(data)
    ## package rv has an as.vector() method which leave this as a classed list
    if(is.object(data)) {
        dim <- as.integer(dim)
        if (!length(dim)) stop("'dim' cannot be of length 0")
        vl <- prod(dim)
        if(length(data) != vl) {
            ## C code allows long vectors, but rep() does not.
            if(vl > .Machine$integer.max)
                stop("'dim' specifies too large an array")
            data <- rep_len(data, vl)
        }
        if(length(dim)) dim(data) <- dim
        if(is.list(dimnames) && length(dimnames)) dimnames(data) <- dimnames
        data
    } else .Internal(array(data, dim, dimnames))
}

deparse1 <- function(expr, collapse = " ", width.cutoff = 500L, ...)
    paste(deparse(expr, width.cutoff, ...), collapse = collapse)

## GNU verbatim from src/library/base/R/New-Internal.R.
args <- function(name) .Internal(args(name))

env.profile <- function(env) .Internal(env.profile(env))

debug <- function(fun, text = "", condition = NULL, signature = NULL) {
    if (is.null(signature))
        .Internal(debug(fun, text, condition))
    else if (requireNamespace("methods"))
        methods:::.debugMethod(fun, text, condition, signature, once = FALSE)
    else stop("failed to load the methods package for debugging by signature")
}

debugonce <- function(fun, text = "", condition = NULL, signature = NULL) {
    if (is.null(signature))
        .Internal(debugonce(fun, text, condition))
    else if (requireNamespace("methods"))
        methods:::.debugMethod(fun, text, condition, signature, once = TRUE)
    else stop("failed to load the methods package for debugging by signature")
}

undebug <- function(fun, signature = NULL) {
    if (is.null(signature))
        .Internal(undebug(fun))
    else if (requireNamespace("methods"))
        methods:::.undebugMethod(fun, signature = signature)
    else stop("failed to load methods package for undebugging by signature")
}

isdebugged <- function(fun, signature = NULL) {
    if (is.null(signature))
        .Internal(isdebugged(fun))
    else if (requireNamespace("methods"))
        methods:::.isMethodDebugged(fun, signature)
    else stop("failed to load methods package for handling signature")
}

Sys.sleep <- function(time) .Internal(Sys.sleep(time))

Sys.glob <- function(paths, dirmark = FALSE) .Internal(Sys.glob(path.expand(paths), dirmark))

readRenviron <- function(path) .Internal(readRenviron(path))

readline <- function(prompt = "") .Internal(readline(prompt))

isatty <- function(con) {
    if (!inherits(con, "terminal"))
        FALSE
    else .Internal(isatty(con))
}

isIncomplete <- function(con) .Internal(isIncomplete(con))

flush.connection <- function(con) .Internal(flush(con))

truncate <- function(con, ...) UseMethod("truncate")

truncate.connection <- function(con, ...) {
    if (!isOpen(con))
        stop("can only truncate an open connection")
    .Internal(truncate(con))
}

sys.parents <- function() .Internal(sys.parents())

sys.status <- function()
    list(sys.calls = sys.calls(), sys.parents = sys.parents(), sys.frames = sys.frames())

setTimeLimit <- function(cpu = Inf, elapsed = Inf, transient = FALSE)
    .Internal(setTimeLimit(cpu, elapsed, transient))

setSessionTimeLimit <- function(cpu = Inf, elapsed = Inf)
    .Internal(setSessionTimeLimit(cpu, elapsed))

mem.maxNSize <- function(nsize = 0) .Internal(mem.maxNSize(nsize))

mem.maxVSize <- function(vsize = 0) .Internal(mem.maxVSize(vsize))

icuGetCollate <- function(type = c("actual", "valid")) {
    type <- match.arg(type)
    .Internal(icuGetCollate(match(type, c("actual", "valid"))))
}

icuSetCollate <- function(...) {
    list(...)
    .Internal(icuSetCollate())
}

browserText <- function(n = 1L) .Internal(browserText(n))

browserCondition <- function(n = 1L) .Internal(browserCondition(n))

browserSetDebug <- function(n = 1L) .Internal(browserSetDebug(n))

debuggingState <- function(on = NULL) .Internal(debugOnOff(on))

libcurlVersion <- function() .Internal(curlVersion())

..getNamespace <- function(name, where) {
    .Internal(getRegisteredNamespace(name)) %||% tryCatch(
        loadNamespace(name),
        error = function(e) {
            tr <- Sys.getenv("_R_NO_REPORT_MISSING_NAMESPACES_")
            if (tr == "false" || (where != "<unknown>" && !nzchar(tr))) {
                warning(
                    gettextf(
                        "namespace %s is not available and has been replaced\nby .GlobalEnv when processing object %s",
                        sQuote(name)[1L],
                        sQuote(where)
                    ),
                    domain = NA,
                    call. = FALSE,
                    immediate. = TRUE
                )
                if (nzchar(Sys.getenv("_R_CALLS_MISSING_NAMESPACES_")))
                    print(sys.calls())
            }
            .GlobalEnv
        }
    )
}

.First.sys <- function() {
    verbose <- getOption("verbose", FALSE)
    for (pkg in getOption("defaultPackages")) {
        res <- require(pkg, quietly = !verbose, warn.conflicts = FALSE, character.only = TRUE)
        if (!res)
            warning(
                gettextf("package %s in options(\"defaultPackages\") was not found", sQuote(pkg)),
                call. = FALSE,
                domain = NA
            )
    }
}

.LC.categories <- c(
    "LC_ALL", "LC_COLLATE", "LC_CTYPE", "LC_MONETARY",
    "LC_NUMERIC", "LC_TIME", "LC_MESSAGES", "LC_PAPER", "LC_MEASUREMENT"
)

.OptRequireMethods <- function() {
    pkg <- "methods"
    if (pkg %in% getOption("defaultPackages"))
        if (!require(pkg, quietly = !getOption("verbose", FALSE),
                     warn.conflicts = FALSE, character.only = TRUE))
            warning("package \"methods\" in options(\"defaultPackages\") was not found",
                    call. = FALSE)
}

.Script <- function(interpreter, script, args, ...) {
    if (.Platform$OS.type == "windows") {
        cmd <- paste(
            shQuote(file.path(R.home("bin"), "Rcmd")),
            file.path("..", "share", interpreter, script),
            args
        )
        system(cmd, invisible = TRUE)
    } else {
        system(
            paste(
                shQuote(file.path(R.home("bin"), "Rcmd")),
                interpreter,
                shQuote(file.path(R.home("share"), interpreter, script)),
                args
            ),
            ...
        )
    }
}

.Internal(delayedAssign(".TAOCP1997init", quote(function(seed) {
    KK <- 100L
    LL <- 37L
    MM <- as.integer(2^30)
    KKK <- KK + KK - 1L
    KKL <- KK - LL
    ss <- seed - (seed %% 2L) + 2L
    X <- integer(KKK)
    for (j in 1L:KK) {
        X[j] <- ss
        ss <- ss + ss
        if (ss >= MM) ss <- ss - MM + 2L
    }
    X[2L] <- X[2L] + 1L
    ss <- seed
    T <- 69L
    while (T > 0) {
        for (j in KK:2L) X[j + j - 1L] <- X[j]
        for (j in seq(KKK, KKL + 1L, -2L)) X[KKK - j + 2L] <- X[j] - (X[j] %% 2L)
        for (j in KKK:(KK + 1L)) if (X[j] %% 2L == 1L) {
            X[j - KKL] <- (X[j - KKL] - X[j]) %% MM
            X[j - KK] <- (X[j - KK] - X[j]) %% MM
        }
        if (ss %% 2L == 1L) {
            for (j in KK:1L) X[j + 1L] <- X[j]
            X[1L] <- X[KK + 1L]
            if (X[KK + 1L] %% 2L == 1L)
                X[LL + 1L] <- (X[LL + 1L] - X[KK + 1L]) %% MM
        }
        if (ss) ss <- ss %/% 2L else T <- T - 1L
    }
    rs <- c(X[(LL + 1L):KK], X[1L:LL])
    invisible(rs)
}), environment(), environment()))

.__H__.cbind <- function(..., deparse.level = 1) .Defunct("base::cbind")
.__H__.rbind <- function(..., deparse.level = 1) .Defunct("base::rbind")

.detach <- function(pos) .Internal(detach(pos))

.expand_R_libs_env_var <- function(x) {
    v <- paste(R.version[c("major", "minor")], collapse = ".")
    s <- Sys.info()
    R_LIBS_USER_default <- function() {
        home <- normalizePath("~", mustWork = FALSE)
        x.y <- paste(
            R.version$major,
            sep = ".",
            strsplit(R.version$minor, ".", fixed = TRUE)[[1L]][1L]
        )
        if (.Platform$OS.type == "windows" && s["machine"] == "x86-64")
            file.path(Sys.getenv("LOCALAPPDATA"), "R", "win-library", x.y)
        else if (.Platform$OS.type == "windows")
            file.path(Sys.getenv("LOCALAPPDATA"), "R", paste0(s["machine"], "-library"), x.y)
        else if (s["sysname"] == "Darwin")
            file.path(home, "Library", "R", s["machine"], x.y, "library")
        else file.path(home, "R", paste0(R.version$platform, "-library"), x.y)
    }
    R_LIBS_SITE_default <- file.path(R.home(), "site-library")
    expand <- function(x, spec, expansion) {
        replace <- sprintf("\\1\\2%s", gsub("([\\])", "\\\\\\1", expansion))
        gsub(paste0("(^|[^%])(%%)*%", spec), replace, x)
    }
    x <- expand(x, "V", v)
    x <- expand(x, "v", sub("\\.[^.]*$", "", v))
    x <- expand(x, "p", R.version$platform)
    x <- expand(x, "a", R.version$arch)
    x <- expand(x, "o", R.version$os)
    x <- expand(x, "U", R_LIBS_USER_default())
    x <- expand(x, "S", R_LIBS_SITE_default)
    gsub("%%", "%", x, fixed = TRUE)
}

.getRequiredPackages <- function(file = "DESCRIPTION", lib.loc = NULL,
                                 quietly = FALSE, useImports = FALSE) {
    pkgInfo <- tools:::.split_description(tools:::.read_description(file))
    .getRequiredPackages2(pkgInfo, quietly, lib.loc, useImports)
    invisible()
}

.getRequiredPackages2 <- function(pkgInfo, quietly = FALSE, lib.loc = NULL,
                                  useImports = FALSE) {
    .findVersion <- function(pkg, lib.loc) {
        pfile <- system.file("Meta", "package.rds", package = pkg, lib.loc = lib.loc)
        if (nzchar(pfile))
            as.numeric_version(readRDS(pfile)$DESCRIPTION["Version"])
    }
    pkgs <- unique(names(pkgInfo$Depends))
    pkgname <- pkgInfo$DESCRIPTION["Package"]
    for (pkg in setdiff(pkgs, "base")) {
        depends <- pkgInfo$Depends[names(pkgInfo$Depends) == pkg]
        attached <- paste0("package:", pkg) %in% search()
        current <- .findVersion(pkg, lib.loc)
        if (is.null(current))
            stop(
                gettextf("package %s required by %s could not be found",
                         sQuote(pkg), sQuote(pkgname)),
                call. = FALSE, domain = NA
            )
        have_vers <- lengths(depends) > 1L
        for (dep in depends[have_vers]) {
            target <- as.numeric_version(dep$version)
            sufficient <- do.call(dep$op, list(current, target))
            if (!sufficient) {
                if (is.null(lib.loc)) lib.loc <- .libPaths()
                allV <- lapply(lib.loc, .findVersion, pkg = pkg)
                versions <- do.call(c, allV[iV <- which(!vapply(allV, is.null, NA))])
                sufficient <- vapply(versions, dep$op, logical(1L), target)
                if (any(sufficient)) {
                    warning(
                        gettextf("version %s of %s masked by %s in %s",
                                 versions[which(sufficient)[1L]], sQuote(pkg),
                                 current, lib.loc[iV[!sufficient][1L]]),
                        call. = FALSE, domain = NA
                    )
                }
                msg <- if (attached)
                    "package %s %s is loaded, but %s %s is required by %s"
                else
                    "package %s %s was found, but %s %s is required by %s"
                stop(
                    gettextf(msg, sQuote(pkg), current, dep$op, target, sQuote(pkgname)),
                    call. = FALSE, domain = NA
                )
            }
        }
        if (!attached) {
            if (!quietly)
                packageStartupMessage(gettextf("Loading required package: %s", pkg), domain = NA)
            library(pkg, character.only = TRUE, logical.return = TRUE,
                    lib.loc = lib.loc, quietly = quietly) ||
                stop(gettextf("package %s could not be loaded", sQuote(pkg)),
                     call. = FALSE, domain = NA)
        }
    }
    if (useImports) {
        nss <- names(pkgInfo$Imports)
        for (ns in nss) loadNamespace(ns, lib.loc)
    }
}

.makeMessage <- function(..., domain = NULL, appendLF = FALSE) {
    msg <- if (...length()) {
        args <- lapply(list(...), as.character)
        if (is.null(domain) || !is.na(domain))
            args <- .Internal(gettext(domain, unlist(args), TRUE))
        paste(args, collapse = "")
    } else ""
    if (appendLF) paste0(msg, "\n") else msg
}

.maskedMsg <- function(same, pkg, by) {
    objs <- strwrap(paste(same, collapse = ", "), indent = 4L, exdent = 4L)
    txt <- if (by) {
        ngettext(
            length(same),
            "The following object is masked _by_ %s:",
            "The following objects are masked _by_ %s:"
        )
    } else {
        ngettext(
            length(same),
            "The following object is masked from %s:",
            "The following objects are masked from %s:"
        )
    }
    sprintf(paste0(txt, "\n\n%s\n"), pkg, paste(objs, collapse = "\n"))
}

.noGenerics <- TRUE

.signalSimpleWarning <- function(msg, call) {
    withRestarts({
        .Internal(.signalCondition(simpleWarning(msg, call), msg, call))
        .Internal(.dfltWarn(msg, call))
    }, muffleWarning = function() NULL)
}

.sys.timezone <- NA_character_

.tryResumeInterrupt <- function() {
    r <- findRestart("resume")
    if (!is.null(r)) invokeRestart(r)
}
