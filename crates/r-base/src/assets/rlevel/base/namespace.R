
topenv <- function(envir = parent.frame(), matchThisEnv = getOption("topLevelEnvironment"))
    .Internal(topenv(envir, matchThisEnv))

getNamespaceExports <- function(ns)
    names(.Internal(rportNamespaceExportsEnv(asNamespace(ns))))

isNamespace <- function(ns) .Internal(isNamespaceEnv(ns))
isBaseNamespace <- function(ns) identical(ns, .BaseNamespaceEnv)

getNamespaceName <- function(ns) {
    ns <- asNamespace(ns)
    if (isBaseNamespace(ns)) "base"
    else .getNamespaceInfo(ns, "spec")[["name"]]
}

getNamespaceImports <- function(ns) {
    ns <- asNamespace(ns)
    if (isBaseNamespace(ns)) NULL
    else ns[[".__NAMESPACE__."]][["imports"]]
}

getNamespaceInfo <- function(ns, which) {
    ns <- asNamespace(ns)
    if (isBaseNamespace(ns)) stop("operation not allowed on base namespace")
    get(which, envir = ns[[".__NAMESPACE__."]])
}

.getNamespace <- function(name) .Internal(getRegisteredNamespace(name))

.getNamespaceInfo <- function(ns, which) ns[[".__NAMESPACE__."]][[which]]

.rmpkg <- function(pkg) sub("package:", "", pkg, fixed=TRUE)

.packages <-
function(all.available = FALSE, lib.loc = NULL)
{
    if(is.null(lib.loc))
        lib.loc <- .libPaths()
    if(all.available) {
	ans <- character()
        for(lib in lib.loc[file.exists(lib.loc)]) {
            a <- list.files(lib, all.files = FALSE, full.names = FALSE)
            pfile <- file.path(lib, a, "Meta", "package.rds")
            ans <- c(ans, a[file.exists(pfile)])
        }
        return(unique(ans))
    } ## else
    s <- search()
    invisible(.rmpkg(s[startsWith(s, "package:")]))
}

path.package <-
function(package = NULL, quiet = FALSE)
{
    if(is.null(package)) package <- .packages()
    if(length(package) == 0L) return(character())
    s <- search()
    searchpaths <-
        lapply(seq_along(s), function(i) attr(as.environment(i), "path"))
    searchpaths[[length(s)]] <- "<builtin:base>"
    pkgs <- paste0("package:", package)
    pos <- match(pkgs, s)
    if(any(m <- is.na(pos))) {
        if(!quiet) {
            if(all(m))
                stop("none of the packages are loaded")
            else
                warning(sprintf(ngettext(as.integer(sum(m)),
                                         "package %s is not loaded",
                                         "packages %s are not loaded"),
                                paste(package[m], collapse=", ")),
                        domain = NA)
        }
        pos <- pos[!m]
    }
    if (!length(pos)) return(NULL)
    unlist(searchpaths[pos], use.names = FALSE)
}

.knownS3Generics <- local({

    ## include the S3 group generics here
    baseGenerics <- c("Math", "Ops", "Summary", "Complex", "matrixOps",
        "as.character", "as.data.frame", "as.environment", "as.matrix", "as.vector",
        "cbind", "labels", "print", "rbind", "rep", "seq", "seq.int",
        "plot", "sequence", "solve", "summary", "t")

    utilsGenerics <- c("edit", "str")

    graphicsGenerics <- c("contour", "hist", "identify", "image",
        ## "plot",
        "lines", "pairs", "points", "text")

    statsGenerics <- c("add1", "AIC", "anova", "biplot", "coef",
        "confint", "deviance", "df.residual", "drop1", "extractAIC",
        "fitted", "formula", "logLik", "model.frame", "model.matrix",
        "predict", "profile", "qqnorm", "residuals", "se.contrast",
        "terms", "update", "vcov")

    tmp <- rep.int(c("base", "utils", "graphics", "stats"),
                   c(length(baseGenerics), length(utilsGenerics),
                     length(graphicsGenerics), length(statsGenerics)))
    names(tmp) <-
        c(baseGenerics, utilsGenerics, graphicsGenerics, statsGenerics)
    tmp
})

.S3PrimitiveGenerics <-
    ## not group generics, *nor* assign/extract ops
    ##			"[", "[[", "$", "@", "[<-", "[[<-", "$<-", "@<-"
  c("anyNA", "as.character", "as.complex", "as.double",
    "as.environment", "as.integer", "as.logical", "as.call",
    "as.numeric", "as.raw",
    "c", "dim", "dim<-", "dimnames", "dimnames<-",
    "is.array", "is.finite",
    "is.infinite", "is.matrix", "is.na", "is.nan", "is.numeric",
    "length", "length<-", "levels<-",
    "log2", "log10",
    "names", "names<-", "rep",
    "seq.int", "xtfrm")

.S3method <- function(generic, class, method) {
    if (missing(method))
        method <- paste(generic, class, sep = ".")
    method <- match.fun(method)
    registerS3method(generic, class, method, envir = parent.frame())
    invisible(NULL)
}

registerS3method <- function(genname, class, method, envir = parent.frame()) {
    addNamespaceS3method <- function(ns, generic, class, method) {
	regs <- rbind(.getNamespaceInfo(ns, "S3methods"),
		      c(generic, class, method, NA_character_))
        setNamespaceInfo(ns, "S3methods", regs)
    }
    groupGenerics <- c("Math", "Ops", "matrixOps", "Summary", "Complex")
    defenv <- if(genname %in% groupGenerics) .BaseNamespaceEnv
    else {
        genfun <- get(genname, envir = envir)
        if(.isMethodsDispatchOn() && methods::is(genfun, "genericFunction"))
            genfun <- methods::finalDefaultMethod(genfun@default)
        if (typeof(genfun) == "closure") environment(genfun)
	else .BaseNamespaceEnv
    }
    if (is.null(table <- defenv[[".__S3MethodsTable__."]])) {
	table <- new.env(hash = TRUE, parent = baseenv())
	defenv[[".__S3MethodsTable__."]] <- table
    }

    if (is.character(method)) {
        assignWrapped <- function(x, method, home, envir) {
            method <- method            # force evaluation
            home <- home                # force evaluation
            delayedAssign(x, get(method, envir = home), assign.env = envir)
        }
        if(!exists(method, envir = envir)) {
            ## need to avoid conflict with any(notex) warning message
            warning(gettextf("S3 method %s was declared but not found",
                             sQuote(method)), call. = FALSE)
        } else {
	    assignWrapped(paste(genname, class, sep = "."), method, home = envir,
			  envir = table)
        }
    }
    else if (is.function(method))
        assign(paste(genname, class, sep = "."), method, envir = table)
    else stop("bad method")
    if (isNamespace(envir) && ! identical(envir, .BaseNamespaceEnv))
        addNamespaceS3method(envir, genname, class, method)
}

.internalGenerics <- c("as.vector", "cbind", "rbind", "unlist", "is.unsorted",
                       "lengths", "nchar", "rep.int", "rep_len")

getExportedValue <- function(ns, name)
    .Internal(getNamespaceValue(ns, name, TRUE))

asS4 <- function(object, flag = TRUE, complete = TRUE)
    .Internal(setS4Object(object, flag, complete))

asS3 <- function(object, flag = TRUE, complete = TRUE)
    .Internal(setS4Object(object, !as.logical(flag), complete))

getNamespace <- function(name) {
    ns <- .Internal(getRegisteredNamespace(name))
    if (is.null(ns)) loadNamespace(name) else ns
}

dynGet <- function(x, ifnotfound = stop(gettextf("%s not found",
                     sQuote(x)), domain = NA),
                   minframe = 1L, inherits = FALSE)
{
    n <- sys.nframe()
    myObj <- structure(list(.b = as.raw(7)), foo = 47L)
    while (n > minframe) {
        n <- n - 1L
        env <- sys.frame(n)
        r <- get0(x, envir = env, inherits = inherits, ifnotfound = myObj)
        if (!identical(r, myObj))
            return(r)
    }
    ifnotfound
}

requireNamespace <- function (package, ..., quietly = FALSE)
{
    package <- as.character(package)[[1L]] # like loadNamespace
    ns <- .Internal(getRegisteredNamespace(package))
    if (is.null(ns) && !quietly) {
        packageStartupMessage(gettextf("Loading required namespace: %s",
                                       package), domain = NA)
    }
    res <- TRUE
    if (is.null(ns) || ...length()) {
        ## not already loaded or ... is non-ecmpty
        ## (LoadNamepace will only look at versionCheck, but this catches
        ## misspelled arguments.)
        value <- tryCatch(loadNamespace(package, ...), error = function(e) e)
        if (inherits(value, "error")) {
            if(quietly) { # invalid 'versionCheck' error should signal
                if(any("versionCheck" == ...names()) &&
                   grepl("versionCheck", conditionMessage(value), fixed=TRUE))
                    stop(value)
            } else {
                msg <- conditionMessage(value)
                cat("Failed with error:  ",
                    sQuote(msg), "\n", file = stderr(), sep = "")
                .Internal(printDeferredWarnings())
            }
            res <- FALSE
        }
    }
    invisible(res)
}

getNamespaceUsers <- function(ns) {
    nsname <- getNamespaceName(asNamespace(ns))
    users <- character()
    for (n in loadedNamespaces()) {
        inames <- names(getNamespaceImports(n))
        if (match(nsname, inames, 0L))
            users <- c(n, users)
    }
    users
}

unloadNamespace <- function(ns) {
    if (!is.character(ns) && !is.environment(ns)) return(invisible(NULL))
    name <- if (is.character(ns)) ns[1L] else getNamespaceName(ns)
    if (!(name %in% loadedNamespaces())) return(invisible(NULL))
    if (name == "base") stop("operation not allowed on base namespace")
    ns <- asNamespace(ns)
    pos <- match(paste0("package:", name), search())
    if (!is.na(pos)) detach(pos = pos)
    # A predecoded namespace has no fresh initializer. Only retire namespaces
    # the session can rebuild, keeping the other packages' detach behavior.
    if (!.Internal(rportCanUnloadNamespace(ns))) return(invisible(NULL))
    users <- getNamespaceUsers(ns)
    if (length(users))
        stop(gettextf("namespace %s is imported by %s so cannot be unloaded",
                      sQuote(name), paste(sQuote(users), collapse = ", ")),
             domain = NA)
    nspath <- .getNamespaceInfo(ns, "path")
    for (fun in rev(getHook(packageEvent(name, "onUnload"))))
        try(fun(name, nspath))
    fun <- ns[[".onUnload"]]
    if (!is.null(fun)) {
        res <- tryCatch(fun(nspath), error = identity)
        if (inherits(res, "error"))
            warning(gettextf("%s failed in %s() for '%s', details:\n  call: %s\n  error: %s",
                             ".onUnload", "unloadNamespace", name,
                             deparse(conditionCall(res))[1L], conditionMessage(res)),
                    call. = FALSE, domain = NA)
    }
    if (identical(ns, .getNamespace(name))) .Internal(unregisterNamespace(name))
    invisible(NULL)
}

.taskCallbacksEnv <- new.env(parent = emptyenv())
.taskCallbacksEnv$next_id <- 1L
.taskCallbacksEnv$handlers <- list()

addTaskCallback <- function(f, data = NULL, name = character()) {
    if (!is.function(f))
        stop("handler must be a function")
    id <- .taskCallbacksEnv$next_id
    .taskCallbacksEnv$next_id <- id + 1L
    nm <- if (length(name) && nzchar(name[1L])) as.character(name[1L]) else as.character(id)
    .taskCallbacksEnv$handlers[[nm]] <- list(id = id, f = f, data = data)
    names(id) <- nm
    id
}

removeTaskCallback <- function(id) {
    if (is.character(id)) {
        existed <- id %in% names(.taskCallbacksEnv$handlers)
        for (nm in id[existed]) .taskCallbacksEnv$handlers[[nm]] <- NULL
        existed
    } else {
        ids <- as.integer(id)
        res <- logical(length(ids))
        for (k in seq_along(ids)) {
            found <- FALSE
            for (nm in names(.taskCallbacksEnv$handlers)) {
                if (identical(.taskCallbacksEnv$handlers[[nm]]$id, ids[k])) {
                    .taskCallbacksEnv$handlers[[nm]] <- NULL
                    found <- TRUE
                    break
                }
            }
            res[k] <- found
        }
        res
    }
}

getTaskCallbackNames <- function() {
    nms <- names(.taskCallbacksEnv$handlers)
    if (is.null(nms)) character() else nms
}

`diag<-` <- function(x, value)
{
    dx <- dim(x)
    if (length(dx) != 2L)
        stop("only matrix diagonals can be replaced")
    len.i <- min(dx)
    len.v <- length(value)
    if (len.v != 1L && len.v != len.i)
        stop("replacement diagonal has wrong length")
    if (len.i) {
        i <- seq_len(len.i)
        x[cbind(i, i)] <- value
    }
    x
}

.traceback <- function(x = NULL,
                       max.lines = getOption("traceback.max.lines",
                                             getOption("deparse.max.lines", -1L)))
{
    stopifnot(length(max.lines) <= 1)
    .is.positive.intlike <- function(x)
        is.numeric(x) && length(x) == 1L && !is.na(x) && as.integer(x) >= 0L
    if (int.x <- .is.positive.intlike(x))
        x <- .Internal(traceback(x))
    if (int.x || (is.null(x) && !is.null(x <- get0(".Traceback", envir = baseenv()))) ||
        is.pairlist(x) || is.list(x))
    {
        valid.max.lines <- .is.positive.intlike(max.lines)
        nlines <- if (valid.max.lines) max.lines + 1L else max.lines
        for (i in seq_along(x)) {
            srcref <- attr(x[[i]], "srcref")
            if (typeof(x[[i]]) == "language")
                x[[i]] <- deparse(x[[i]], nlines = nlines)
            if (valid.max.lines && length(x[[i]]) > max.lines) {
                x[[i]] <- x[[i]][seq_len(max.lines)]
                attr(x[[i]], "truncated") <- TRUE
            }
            attr(x[[i]], "srcref") <- srcref
        }
    }
    x
}

traceback <- function(x = NULL,
                      max.lines = getOption("traceback.max.lines",
                                            getOption("deparse.max.lines", -1L)))
{
    n <- length(x <- .traceback(x, max.lines = max.lines))
    if (n == 0L)
        cat(gettext("No traceback available"), "\n")
    else {
        for (i in 1L:n) {
            xi <- x[[i]]
            label <- paste0(n - i + 1L, ": ")
            m <- length(xi)
            srcloc <- if (!is.null(srcref <- attr(xi, "srcref"))) {
                srcfile <- attr(srcref, "srcfile")
                paste0(" at ", basename(srcfile$filename), "#", srcref[1L])
            }
            if (isTRUE(attr(xi, "truncated"))) {
                xi <- c(xi, " ...")
                m <- length(xi)
            }
            if (!is.null(srcloc))
                xi[m] <- paste0(xi[m], srcloc)
            if (m > 1)
                label <- c(label, rep(substr("          ", 1L,
                                             nchar(label, type = "w")),
                                      m - 1L))
            cat(paste0(label, xi), sep = "\n")
        }
    }
    invisible(x)
}

use <- function(package, include.only, pos = 2)
    invisible(library(package, pos = pos, lib.loc = NULL, character.only = TRUE,
        logical.return = TRUE, include.only = include.only, attach.required = FALSE))

findPackageEnv <- function(info) {
    if (info %in% search())
        return(as.environment(info))
    message(gettextf("Attempting to load the environment %s", sQuote(info)), domain = NA)
    if (require(substr(info, 9L, 1000L), character.only = TRUE, quietly = TRUE))
        return(as.environment(info))
    message("Specified environment not found: using '.GlobalEnv' instead")
    .GlobalEnv
}

packageHasNamespace <- function(package, package.lib)
    file.exists(file.path(package.lib, package, "NAMESPACE"))

loadingNamespaceInfo <- function()
    dynGet("__LoadingNamespaceInfo__", stop("not loading a namespace"))

setNamespaceInfo <- function(ns, which, val) {
    ns <- asNamespace(ns, base.OK = FALSE)
    info <- ns[[".__NAMESPACE__."]]
    info[[which]] <- val
}

importIntoEnv <- function(impenv, impnames, expenv, expnames) {
    exports <- getNamespaceInfo(expenv, "exports")
    expvals <- mget(expnames, envir = exports, inherits = FALSE, ifnotfound = list(NULL))
    if (!all(eie <- lengths(expvals) != 0L)) {
        miss <- expnames[!eie]
        if (all(startsWith(miss, ".__C__"))) {
            miss <- sub("^\\.__C__", "", miss)
            stop(sprintf(ngettext(length(miss),
                "class %s is not exported by 'namespace:%s'",
                "classes %s are not exported by 'namespace:%s'"),
                paste(paste0("\"", miss, "\""), collapse = ", "),
                getNamespaceName(expenv)), call. = FALSE, domain = NA)
        }
        else {
            stop(sprintf(ngettext(length(miss),
                "object %s is not exported by 'namespace:%s'",
                "objects %s are not exported by 'namespace:%s'"),
                paste(sQuote(miss), collapse = ", "), getNamespaceName(expenv)),
                call. = FALSE, domain = NA)
        }
    }
    expnames <- unlist(expvals, recursive = FALSE)
    if (is.null(impnames)) impnames <- character()
    if (is.null(expnames)) expnames <- character()
    .Internal(importIntoEnv(impenv, impnames, expenv, expnames))
}

.Autoloaded <- NULL

autoload <- function(name, package, reset = FALSE, ...) {
    if (!reset && exists(name, envir = .GlobalEnv, inherits = FALSE))
        stop("an object with that name already exists")
    m <- match.call()
    m[[1L]] <- as.name("list")
    newcall <- eval(m, parent.frame())
    newcall <- as.call(c(as.name("autoloader"), newcall))
    newcall$reset <- NULL
    if (is.na(match(package, .Autoloaded)))
        assign(".Autoloaded", c(package, .Autoloaded), envir = .AutoloadEnv)
    do.call(delayedAssign, list(name, newcall, .GlobalEnv, .AutoloadEnv))
    invisible()
}

autoloader <- function(name, package, ...) {
    name <- paste0(name, "")
    rm(list = name, envir = .AutoloadEnv, inherits = FALSE)
    m <- match.call()
    m$name <- NULL
    m[[1L]] <- as.name("library")
    eval(m, .GlobalEnv)
    autoload(name, package, reset = TRUE, ...)
    where <- match(paste0("package:", package), search())
    if (exists(name, where = where, inherits = FALSE))
        eval(as.name(name), as.environment(where))
    else stop(gettextf("autoloader did not find '%s' in '%s'", name, package), domain = NA)
}
