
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
    # A predecoded namespace has no fresh initializer. Still run user
    # onUnload hooks in reverse order, only skipping teardown if the
    # session cannot rebuild the namespace.
    users <- getNamespaceUsers(ns)
    if (length(users))
        stop(gettextf("namespace %s is imported by %s so cannot be unloaded",
                      sQuote(name), paste(sQuote(users), collapse = ", ")),
             domain = NA)
    nspath <- .getNamespaceInfo(ns, "path")
    for (fun in rev(getHook(packageEvent(name, "onUnload"))))
        try(fun(name, nspath))
    if (!.Internal(rportCanUnloadNamespace(ns))) return(invisible(NULL))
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

.mergeExportMethods <- function(new, ns) {
    newMethods <- new[startsWith(new, ".__M__")]
    nsimports <- parent.env(ns)
    for (what in newMethods) {
        if (!is.null(m1 <- nsimports[[what]])) {
            m2 <- get(what, envir = ns)
            ns[[what]] <- methods::mergeMethods(m1, m2)
        }
    }
}

.mergeImportMethods <- function(impenv, expenv, metaname) {
    impMethods <- impenv[[metaname]]
    if (!is.null(impMethods))
        impenv[[metaname]] <- methods:::.mergeMethodsTable2(
            impMethods, newtable = expenv[[metaname]], expenv, metaname)
    impMethods
}

namespaceExport <- function(ns, vars) {
    if (environmentIsLocked(ns))
        stop("cannot add to exports of a sealed namespace")
    ns <- asNamespace(ns, base.OK = FALSE)
    if (length(vars)) {
        addExports <- function(ns, new) {
            exports <- .getNamespaceInfo(ns, "exports")
            expnames <- names(new)
            objs <- names(exports)
            ex <- expnames %in% objs
            if (any(ex))
                warning(sprintf(ngettext(sum(ex),
                    "previous export '%s' is being replaced",
                    "previous exports '%s' are being replaced"),
                    paste(sQuote(expnames[ex]), collapse = ", ")),
                    call. = FALSE, domain = NA)
            list2env(as.list(new), exports)
        }
        makeImportExportNames <- function(spec) {
            old <- as.character(spec)
            new <- names(spec)
            if (is.null(new)) new <- old
            else {
                change <- !nzchar(new)
                new[change] <- old[change]
            }
            names(old) <- new
            old
        }
        new <- makeImportExportNames(unique(vars))
        undef <- new[!new %in% names(ns)]
        undef <- undef[!vapply(undef, exists, NA, envir = ns)]
        if (length(undef)) {
            undef <- do.call("paste", as.list(c(undef, sep = ", ")))
            undef <- gsub("^\\.__C__", "class ", undef)
            stop(gettextf("undefined exports: %s", undef), domain = NA)
        }
        if (.isMethodsDispatchOn())
            .mergeExportMethods(new, ns)
        addExports(ns, new)
    }
}

namespaceImport <- function(self, ..., from = NULL, except = character(0L))
    for (ns in list(...))
        namespaceImportFrom(self, asNamespace(ns), from = from, except = except)

namespaceImportFrom <- function(self, ns, vars, generics, packages,
                                from = "non-package environment",
                                except = character(0L)) {
    addImports <- function(ns, from, what) {
        imp <- structure(list(what), names = getNamespaceName(from))
        imports <- getNamespaceImports(ns)
        setNamespaceInfo(ns, "imports", c(imports, imp))
    }
    makeImportExportNames <- function(spec) {
        old <- as.character(spec)
        new <- names(spec)
        if (is.null(new)) new <- old
        else {
            change <- !nzchar(new)
            new[change] <- old[change]
        }
        names(old) <- new
        old
    }
    whichMethodMetaNames <- function(impvars) {
        if (!.isMethodsDispatchOn()) return(numeric())
        seq_along(impvars)[startsWith(impvars, ".__T__")]
    }
    genericPackage <- function(f) {
        if (methods::is(f, "genericFunction")) f@package
        else if (is.primitive(f)) "base"
        else "<unknown>"
    }
    if (is.character(self)) self <- getNamespace(self)
    ns <- asNamespace(ns)
    nsname <- getNamespaceName(ns)
    impvars <- if (missing(vars)) {
        stoplist <- c(".__NAMESPACE__.", ".__S3MethodsTable__.",
            ".packageName", ".First.lib", ".Last.lib", ".onLoad",
            ".onAttach", ".onDetach", ".conflicts.OK", ".noGenerics")
        vars <- getNamespaceExports(ns)
        vars <- vars[!vars %in% stoplist]
    } else vars
    impvars <- impvars[!impvars %in% except]
    impvars <- makeImportExportNames(impvars)
    impnames <- names(impvars)
    if (anyDuplicated(impnames)) {
        stop(gettextf("duplicate import names %s",
            paste(sQuote(impnames[duplicated(impnames)]), collapse = ", ")), domain = NA)
    }
    if (isNamespace(self)) {
        if (isBaseNamespace(self)) {
            impenv <- self
            msg <- gettext("replacing local value with import %s when loading %s")
            register <- FALSE
        } else {
            if (environmentIsLocked(self))
                stop("cannot import into a sealed namespace")
            impenv <- parent.env(self)
            msg <- gettext("replacing previous import by %s when loading %s")
            register <- TRUE
        }
    } else if (is.environment(self)) {
        impenv <- self
        msg <- gettext("replacing local value with import %s when loading %s")
        register <- FALSE
    } else stop("invalid import target")
    which <- whichMethodMetaNames(impvars)
    if (length(which)) {
        delete <- integer()
        for (i in which) {
            methodsTable <- .mergeImportMethods(impenv, ns, impvars[[i]])
            if (!is.null(methodsTable)) {
                delete <- c(delete, i)
                if (!missing(generics)) {
                    genName <- generics[[i]]
                    fdef <- methods::getGeneric(genName, where = impenv, package = packages[[i]])
                    if (is.null(fdef))
                        warning(gettextf("found methods to import for function %s but not the generic itself",
                            sQuote(genName)), call. = FALSE, domain = NA)
                    else methods:::.updateMethodsInTable(fdef, ns, TRUE)
                }
            }
        }
        if (length(delete)) {
            impvars <- impvars[-delete]
            impnames <- impnames[-delete]
        }
    }
    for (n in impnames) if (!is.null(genImp <- impenv[[n]])) {
        if (.isMethodsDispatchOn() && methods::isGeneric(n, ns)) {
            genNs <- genericPackage(get(n, envir = ns))
            if (identical(genNs, genericPackage(genImp))) next
            genImpenv <- environmentName(environment(genImp))
            if (!identical(genNs, genImpenv) || methods::isGeneric(n, impenv)) {
            } else next
        }
        if (identical(genImp, get(n, ns))) next
        if (isNamespace(self) && !isBaseNamespace(self)) {
            current <- getNamespaceInfo(self, "imports")
            poss <- lapply(rev(current), `[`, n)
            poss <- poss[!vapply(poss, is.na, NA)]
            if (length(poss) >= 1L) {
                prev <- names(poss)[1L]
                warning(sprintf(gettext("replacing previous import %s by %s when loading %s"),
                    sQuote(paste(prev, n, sep = "::")),
                    sQuote(paste(nsname, n, sep = "::")), sQuote(from)),
                    call. = FALSE, domain = NA)
            } else warning(sprintf(msg, sQuote(paste(nsname, n, sep = "::")), sQuote(from)),
                call. = FALSE, domain = NA)
        } else {
            warning(sprintf(msg, sQuote(paste(nsname, n, sep = "::")), sQuote(from)),
                call. = FALSE, domain = NA)
        }
    }
    importIntoEnv(impenv, impnames, ns, impvars)
    if (register)
        addImports(self, ns, if (missing(vars)) TRUE else impvars)
}

namespaceImportClasses <- function(self, ns, vars, from = NULL) {
    for (i in seq_along(vars))
        vars[[i]] <- methods::classMetaName(vars[[i]])
    namespaceImportFrom(self, asNamespace(ns), vars, from = from)
}

namespaceImportMethods <- function(self, ns, vars, from = NULL) {
    allVars <- character()
    generics <- character()
    packages <- character()
    allFuns <- methods:::.getGenerics(ns)
    allPackages <- attr(allFuns, "package")
    pkg <- methods::getPackageName(ns)
    found <- vars %in% allFuns
    if (!all(found)) {
        message(sprintf(ngettext(sum(!found),
            "No methods found in package %s for request: %s when loading %s",
            "No methods found in package %s for requests: %s when loading %s"),
            sQuote(pkg), paste(sQuote(vars[!found]), collapse = ", "),
            sQuote(getNamespaceName(self))), domain = NA)
        vars <- vars[found]
    }
    for (i in seq_along(allFuns)) {
        g <- allFuns[[i]]
        p <- allPackages[[i]]
        if (exists(g, envir = self, inherits = FALSE) || g %in% vars) {
            tbl <- methods:::.TableMetaName(g, p)
            if (is.null(.mergeImportMethods(self, ns, tbl))) {
                allVars <- c(allVars, tbl)
                generics <- c(generics, g)
                packages <- c(packages, p)
            }
        }
        if (g %in% vars && !exists(g, envir = self, inherits = FALSE)) {
            if (!is.null(f <- get0(g, envir = ns)) && methods::is(f, "genericFunction")) {
                allVars <- c(allVars, g)
                generics <- c(generics, g)
                packages <- c(packages, p)
            } else if (!g %in% c("as.vector", "is.unsorted", "unlist")) {
                fun <- methods::getFunction(g, mustFind = FALSE, where = self)
                if (!is.primitive(fun) && !methods::is(fun, "genericFunction"))
                    warning(gettextf("No generic function %s found corresponding to requested imported methods from package %s when loading %s (malformed exports?)",
                        sQuote(g), sQuote(pkg), sQuote(from)), domain = NA, call. = FALSE)
            }
        }
    }
    namespaceImportFrom(self, asNamespace(ns), allVars, generics, packages, from = from)
}

registerS3methods <- function(info, package, env) {
    n <- NROW(info)
    if (n == 0L) return()
    assignWrapped <- function(x, method, home, envir) {
        method <- method
        home <- home
        delayedAssign(x, get(method, envir = home), assign.env = envir)
    }
    overwrite <- matrix(NA_character_, 0L, 2L)
    .registerS3method <- function(genname, class, method, nm, envir) {
        defenv <- if (!is.na(w <- .knownS3Generics[genname]))
            asNamespace(w)
        else {
            if (is.null(genfun <- get0(genname, envir = parent.env(envir))))
                stop(gettextf("object '%s' not found whilst loading namespace '%s'",
                    genname, package), call. = FALSE, domain = NA)
            if (.isMethodsDispatchOn() && methods::is(genfun, "genericFunction"))
                genfun <- genfun@default
            if (typeof(genfun) == "closure") environment(genfun)
            else .BaseNamespaceEnv
        }
        if (is.null(table <- defenv[[".__S3MethodsTable__."]])) {
            table <- new.env(hash = TRUE, parent = baseenv())
            defenv[[".__S3MethodsTable__."]] <- table
        }
        e <- tryCatch(table[[nm]], error = function(e) NULL)
        if (!is.null(e) && !identical(e, get(method, envir = envir))) {
            current <- environmentName(environment(e))
            overwrite <<- rbind(overwrite, c(as.vector(nm), current))
        }
        assignWrapped(nm, method, home = envir, envir = table)
    }
    methname <- paste(info[, 1L], info[, 2L], sep = ".")
    z <- is.na(info[, 3L])
    info[z, 3L] <- methname[z]
    if (ncol(info) == 3L) info <- cbind(info, NA_character_)
    Info <- cbind(info[, 1L:3L, drop = FALSE], methname, info[, 4L])
    loc <- names(env)
    if (any(notex <- match(info[, 3L], loc, nomatch = 0L) == 0L)) {
        found <- vapply(info[notex, 3L], exists, logical(1L), envir = parent.env(env))
        notex[notex] <- !found
        if (any(notex)) {
            warning(sprintf(ngettext(sum(notex),
                "S3 method %s was declared in NAMESPACE but not found",
                "S3 methods %s were declared in NAMESPACE but not found"),
                paste(sQuote(info[notex, 3L]), collapse = ", ")),
                call. = FALSE, domain = NA)
            Info <- Info[!notex, , drop = FALSE]
        }
    }
    eager <- is.na(Info[, 5L])
    delayed <- Info[!eager, , drop = FALSE]
    Info <- Info[eager, , drop = FALSE]
    l2 <- localGeneric <- Info[, 1L] %in% loc
    if (.isMethodsDispatchOn())
        for (i in which(localGeneric)) {
            genfun <- get(Info[i, 1L], envir = env)
            if (methods::is(genfun, "genericFunction")) {
                localGeneric[i] <- FALSE
                registerS3method(Info[i, 1L], Info[i, 2L], Info[i, 3L], env)
            }
        }
    if (any(localGeneric)) {
        lin <- Info[localGeneric, , drop = FALSE]
        S3MethodsTable <- env[[".__S3MethodsTable__."]]
        .Internal(importIntoEnv(S3MethodsTable, lin[, 4L], env, lin[, 3L]))
    }
    fin <- Info[!l2, , drop = FALSE]
    for (i in seq_len(nrow(fin)))
        .registerS3method(fin[i, 1L], fin[i, 2L], fin[i, 3L], fin[i, 4L], env)
    register_S3_method_delayed <- function(pkg, gen, cls, fun) {
        pkg <- pkg; gen <- gen; cls <- cls; fun <- fun
        if (isNamespaceLoaded(pkg))
            registerS3method(gen, cls, fun, envir = asNamespace(pkg))
        setHook(packageEvent(pkg, "onLoad"), function(...) {
            registerS3method(gen, cls, fun, envir = asNamespace(pkg))
        })
    }
    if (nrow(delayed)) {
        for (i in seq_len(nrow(delayed))) {
            gen <- delayed[i, 1L]
            cls <- delayed[i, 2L]
            fun <- get(delayed[i, 3L], envir = env)
            pkg <- delayed[i, 5L]
            register_S3_method_delayed(pkg, gen, cls, fun)
        }
    }
    nsI <- getNamespaceInfo(env, "S3methods")
    if (!is.null(p1 <- ncol(nsI)) && !is.null(p2 <- ncol(info)) && p1 != p2)
        stop(gettextf("While loading namespace \"%s\": \"%s\" differ in ncol(.), env=%d, newNS=%d.",
            package, "S3methods", p1, p2), domain = NA)
    setNamespaceInfo(env, "S3methods", rbind(info, nsI))
}

parseNamespaceFile <- function(package, package.lib, mustExist = TRUE) {
    namespaceFilePath <- function(package, package.lib)
        file.path(package.lib, package, "NAMESPACE")
    nativeRoutineMap <- function(useRegistration, symbolNames, fixes) {
        proto <- list(useRegistration = FALSE, symbolNames = character())
        class(proto) <- "NativeRoutineMap"
        mergeNativeRoutineMaps(proto, useRegistration, symbolNames, fixes)
    }
    mergeNativeRoutineMaps <- function(map, useRegistration, symbolNames, fixes) {
        if (!useRegistration)
            names(symbolNames) <- paste0(fixes[1L], names(symbolNames), fixes[2L])
        else map$registrationFixes <- fixes
        map$useRegistration <- map$useRegistration || useRegistration
        map$symbolNames <- c(map$symbolNames, symbolNames)
        map
    }
    nsFile <- namespaceFilePath(package, package.lib)
    descfile <- file.path(package.lib, package, "DESCRIPTION")
    enc <- if (file.exists(descfile)) read.dcf(file = descfile, "Encoding")[1L] else NA_character_
    if (file.exists(nsFile))
        directives <- if (!is.na(enc) && !Sys.getlocale("LC_CTYPE") %in% c("C", "POSIX")) {
            lines <- readLines(nsFile, warn = FALSE)
            tmp <- iconv(lines, from = enc, to = "")
            bad <- which(is.na(tmp))
            comm <- grep("^[[:space:]]*#", lines[bad], invert = TRUE, useBytes = TRUE)
            if (length(bad[comm]))
                stop("unable to re-encode some lines in NAMESPACE file")
            tmp <- iconv(lines, from = enc, to = "", sub = "byte")
            con <- textConnection(tmp)
            on.exit(close(con))
            parse(con, keep.source = FALSE, srcfile = NULL)
        } else parse(nsFile, keep.source = FALSE, srcfile = NULL)
    else if (mustExist)
        stop(gettextf("package %s has no 'NAMESPACE' file", sQuote(package)), domain = NA)
    else directives <- NULL
    exports <- character()
    exportPatterns <- character()
    exportClasses <- character()
    exportClassPatterns <- character()
    exportMethods <- character()
    imports <- list()
    importMethods <- list()
    importClasses <- list()
    dynlibs <- character()
    nS3methods <- 1000L
    S3methods <- matrix(NA_character_, nS3methods, 4L)
    nativeRoutines <- list()
    nS3 <- 0L
    parseDirective <- function(e) {
        asChar <- function(cc) {
            r <- if (length(cc) <= 1L) as.character(cc)
            else vapply(cc, function(e) {
                if (is.character(e)) e
                else if (is.name(e)) as.character(e)
                else deparse1(e)
            }, "", USE.NAMES = FALSE)
            if (any(r == ""))
                stop(gettextf("empty name in directive '%s' in 'NAMESPACE' file",
                    as.character(e[[1L]])), domain = NA)
            r
        }
        evalToChar <- function(cc) {
            vars <- all.vars(cc)
            names(vars) <- vars
            as.character(eval(eval(call("substitute", cc, as.list(vars))), .GlobalEnv))
        }
        switch(as.character(e[[1L]]),
            `if` = if (eval(e[[2L]], .GlobalEnv)) parseDirective(e[[3L]])
                   else if (length(e) == 4L) parseDirective(e[[4L]]),
            `{` = for (ee in as.list(e[-1L])) parseDirective(ee),
            `=` = , `<-` = {
                parseDirective(e[[3L]])
                if (as.character(e[[3L]][[1L]]) == "useDynLib")
                    names(dynlibs)[length(dynlibs)] <<- asChar(e[[2L]])
            },
            export = {
                exp <- e[-1L]
                exp <- structure(asChar(exp), names = names(exp))
                exports <<- c(exports, exp)
            },
            exportPattern = {
                pat <- asChar(e[-1L])
                exportPatterns <<- c(pat, exportPatterns)
            },
            exportClassPattern = {
                pat <- asChar(e[-1L])
                exportClassPatterns <<- c(pat, exportClassPatterns)
            },
            exportClass = , exportClasses = {
                exportClasses <<- c(asChar(e[-1L]), exportClasses)
            },
            exportMethods = {
                exportMethods <<- c(asChar(e[-1L]), exportMethods)
            },
            import = {
                except <- e$except
                e$except <- NULL
                pkgs <- as.list(asChar(e[-1L]))
                if (!is.null(except))
                    pkgs <- lapply(pkgs, list, except = evalToChar(except))
                imports <<- c(imports, pkgs)
            },
            importFrom = {
                imp <- e[-1L]
                ivars <- imp[-1L]
                inames <- names(ivars)
                imp <- list(asChar(imp[1L]), structure(asChar(ivars), names = inames))
                imports <<- c(imports, list(imp))
            },
            importClassFrom = , importClassesFrom = {
                imp <- asChar(e[-1L])
                pkg <- imp[[1L]]
                impClasses <- imp[-1L]
                importClasses <<- c(importClasses, list(list(asChar(pkg), asChar(impClasses))))
            },
            importMethodsFrom = {
                imp <- asChar(e[-1L])
                pkg <- imp[[1L]]
                impMethods <- imp[-1L]
                importMethods <<- c(importMethods, list(list(asChar(pkg), asChar(impMethods))))
            },
            useDynLib = {
                dyl <- as.character(e[2L])
                dynlibs <<- structure(c(dynlibs, dyl),
                    names = c(names(dynlibs),
                        ifelse(!is.null(names(e)) && nzchar(names(e)[2L]), names(e)[2L], "")))
                if (length(e) > 2L) {
                    symNames <- as.character(e[-c(1L, 2L)])
                    names(symNames) <- names(e[-c(1L, 2L)])
                    if (length(names(symNames)) == 0L) names(symNames) <- symNames
                    else if (any(w <- names(symNames) == "")) names(symNames)[w] <- symNames[w]
                    dup <- duplicated(names(symNames))
                    if (any(dup))
                        warning(gettextf("duplicate symbol names %s in useDynLib(\"%s\")",
                            paste(sQuote(names(symNames)[dup]), collapse = ", "), dyl),
                            domain = NA, call. = FALSE)
                    symNames <- symNames[!dup]
                    fixes <- c("", "")
                    idx <- match(".fixes", names(symNames))
                    if (!is.na(idx)) {
                        if (nzchar(symNames[idx])) {
                            ee <- parse(text = symNames[idx], keep.source = FALSE, srcfile = NULL)[[1L]]
                            val <- if (is.call(ee)) eval(ee, .GlobalEnv) else as.character(ee)
                            if (length(val)) fixes[seq_along(val)] <- val
                        }
                        symNames <- symNames[-idx]
                    }
                    useRegistration <- FALSE
                    idx <- match(".registration", names(symNames))
                    if (!is.na(idx)) {
                        useRegistration <- as.logical(symNames[idx])
                        symNames <- symNames[-idx]
                    }
                    nativeRoutines[[dyl]] <<- if (dyl %in% names(nativeRoutines))
                        mergeNativeRoutineMaps(nativeRoutines[[dyl]], useRegistration, symNames, fixes)
                    else nativeRoutineMap(useRegistration, symNames, fixes)
                }
            },
            S3method = {
                spec <- e[-1L]
                if (length(spec) != 2L && length(spec) != 3L)
                    stop(gettextf("bad 'S3method' directive: %s", deparse(e)),
                         call. = FALSE, domain = NA)
                nS3 <<- nS3 + 1L
                if (nS3 > nS3methods) {
                    old <- S3methods
                    nold <- nS3methods
                    nS3methods <<- nS3methods * 2L
                    new <- matrix(NA_character_, nS3methods, 4L)
                    ind <- seq_len(nold)
                    for (i in 1:4) new[ind, i] <- old[ind, i]
                    S3methods <<- new
                    rm(old, new)
                }
                if (is.call(gen <- spec[[1L]]) && identical(as.character(gen[[1L]]), "::")) {
                    pkg <- as.character(gen[[2L]])[1L]
                    gen <- as.character(gen[[3L]])[1L]
                    S3methods[nS3, c(seq_along(spec), 4L)] <<- c(gen, asChar(spec[-1L]), pkg)
                } else S3methods[nS3, seq_along(spec)] <<- asChar(spec)
            },
            stop(gettextf("unknown namespace directive: %s", deparse(e, nlines = 1L)),
                 call. = FALSE, domain = NA))
    }
    for (e in directives) parseDirective(e)
    dynlibs <- dynlibs[!duplicated(dynlibs)]
    list(imports = imports, exports = exports, exportPatterns = unique(exportPatterns),
         importClasses = importClasses, importMethods = importMethods,
         exportClasses = unique(exportClasses), exportMethods = unique(exportMethods),
         exportClassPatterns = unique(exportClassPatterns), dynlibs = dynlibs,
         nativeRoutines = nativeRoutines,
         S3methods = unique(S3methods[seq_len(nS3), , drop = FALSE]))
}
