local({
    siteLibrary <- character()
    .Internal(makeActiveBinding(
        as.name(".Library.site"),
        function(v) {
            if (!missing(v)) siteLibrary <<- v
            siteLibrary
        },
        baseenv()
    ))
})

# Expand each component through list.files, respecting both browser roots
# and the native host path policy. Never hand a path pattern to a shell.
.libraryGlob <- function(path) {
    if (is.na(path) || !nzchar(path)) return(character())
    if (!grepl("[*?[]", path)) return(path)
    dirs <- if (startsWith(path, "/")) "/" else "."
    for (leaf in strsplit(path, "/", fixed = TRUE)[[1L]]) {
        if (!nzchar(leaf)) next
        if (!grepl("[*?[]", leaf)) {
            dirs <- file.path(dirs, leaf)
            next
        }
        rx <- "^"
        in.set <- FALSE
        for (ch in strsplit(leaf, "", fixed = TRUE)[[1L]]) {
            if (ch == "[") in.set <- TRUE
            if (ch == "]") in.set <- FALSE
            if (!in.set) {
                if (ch == "*") ch <- ".*"
                else if (ch == "?") ch <- "."
                else if (ch %in% c(".", "+", "^", "$", "|", "(", ")", "{", "}", "\\")) ch <- paste0("\\", ch)
            }
            rx <- paste0(rx, ch)
        }
        dirs <- unlist(lapply(dirs, list.files, pattern = paste0(rx, "$"),
                              full.names = TRUE, all.files = startsWith(leaf, "."), no.. = TRUE),
                       use.names = FALSE)
        if (!length(dirs)) return(character())
    }
    dirs
}

.libPaths <- function(new, include.site = TRUE) {
    if (missing(new)) {
        paths <- .Internal(.libPaths())
        return(if (length(paths)) paths else .Library)
    }
    if (!is.character(new)) stop("invalid 'path' argument")
    paths <- unlist(lapply(path.expand(new), .libraryGlob), use.names = FALSE)
    paths <- c(paths, if (include.site) .Library.site, .Library)
    present <- dir.exists(paths)
    normalized <- normalizePath(paths[present], "/")
    # Upload paths are relative to the virtual root. Preserve their spelling
    # when a script saves and restores .libPaths(), including before upload.
    absolute <- present & startsWith(paths, "/")
    paths[absolute] <- normalized[absolute[present]]
    invisible(.Internal(.libPaths(normalized, paths)))
}
packageStartupMessage <- function(..., domain = NULL, appendLF = TRUE) {
    call <- sys.call()
    pieces <- unlist(lapply(list(...), as.character), use.names = FALSE)
    if (length(pieces) && (is.null(domain) || !is.na(domain)))
        pieces <- gettext(pieces, domain = domain)
    msg <- paste(pieces, collapse = "")
    if (appendLF) msg <- paste0(msg, "\n")
    message(structure(list(message = msg, call = call),
        class = c("packageStartupMessage", "simpleMessage", "message", "condition")))
}

format.libraryIQR <- function(x, ...) {
    db <- x$results
    if (!nrow(db)) return(character())
    out <- character()
    width <- 0.9 * getOption("width")
    indent <- floor(width / 3)
    for (lib in unique(db[, "LibPath"])) {
        rows <- db[, "LibPath"] == lib
        names <- db[rows, "Package"]
        titles <- db[rows, "Title"]
        sep <- if (length(out)) "\n" else ""
        lines <- sprintf("%sPackages in library %s:\n", sep, sQuote(lib))
        for (i in seq_along(names)) {
            pad <- indent - nchar(names[i], type = "width")
            gap <- if (pad < 3L) paste0("\n", strrep(" ", indent)) else strrep(" ", pad)
            text <- strwrap(titles[i], width = width - indent)
            lines <- c(lines, paste0(names[i], gap, paste(text, collapse = paste0("\n", strrep(" ", indent)))))
        }
        names(lines) <- paste0(lib, seq_along(lines))
        out <- c(out, lines)
    }
    c(out, x$footer)
}

print.libraryIQR <- function(x, ...) {
    lines <- format.libraryIQR(x)
    if (length(lines)) cat(paste(lines, collapse = "\n"), "\n", sep = "")
    else message("no packages found")
    invisible(x)
}


conflictRules <- local({
    rules <- new.env(parent = emptyenv())
    function(pkg, mask.ok = NULL, exclude = NULL) {
        if (missing(mask.ok) && missing(exclude)) return(rules[[pkg]])
        rules[[pkg]] <- list(mask.ok = mask.ok, exclude = exclude)
    }
})

.libraryConflicts <- function(pkg, attached, warn, mask.ok, policy) {
    path <- search()
    pos <- match(attached, path)
    env <- as.environment(attached)
    exports <- setdiff(names(env), c("last.dump", "last.warning", ".Last.value",
        ".Random.seed", ".Last.lib", ".onDetach", ".packageName", ".noGenerics",
        ".required", ".no_S3_generics", ".Depends", ".requireCachedGenerics"))
    if (!isTRUE(policy$error) && exists(".conflicts.OK", envir = env, inherits = FALSE))
        return(invisible(NULL))
    # A method table records the generic's defining package after the last colon.
    # An implicit generic for another package's function is normally compatible.
    tables <- exports[startsWith(exports, ".__T__")]
    allow.generics <- if (isTRUE(policy$error)) isTRUE(policy$generics.ok)
                      else !isFALSE(policy$generics.ok)
    if (length(tables) && allow.generics && .isMethodsDispatchOn() &&
        !exists(".noGenerics", envir = asNamespace(pkg), inherits = FALSE)) {
        pattern <- "^\\.__T__(.*):([^:]+)$"
        owner <- sub(pattern, "\\2", tables)
        implicit <- sub(pattern, "\\1", tables[owner != pkg])
        exports <- setdiff(exports, implicit)
    }
    exports <- exports[!startsWith(exports, ".__")]
    issues <- list()
    rejected <- ""
    describe <- function(same, name, by) {
        what <- if (length(same) == 1L) "object is" else "objects are"
        direction <- if (by) "_by_" else "from"
        text <- strwrap(paste(sort(same), collapse = ", "), indent = 4L, exdent = 4L)
        sprintf("The following %s masked %s %s:\n\n%s\n",
                what, direction, sQuote(name), paste(text, collapse = "\n"))
    }
    for (i in seq_along(path)) {
        name <- path[i]
        if (i == pos || name %in% c("Autoloads", "CheckExEnv")) next
        other <- as.environment(name)
        same <- intersect(names(other), exports)
        if (!length(same)) next
        same <- same[vapply(same, function(key) {
            a <- get(key, envir = env, inherits = FALSE)
            b <- get(key, envir = other, inherits = FALSE)
            is.function(a) == is.function(b) &&
                !identical(a, b, ignore.environment = name == "package:base")
        }, logical(1L))]
        if (!length(same)) next
        issues[[name]] <- same
        target <- sub("^package:", "", name)
        if (!isTRUE(policy$error) || target %in% policy$can.mask) next
        allowed <- if (is.list(mask.ok)) mask.ok[[target]] else mask.ok
        if (isTRUE(allowed)) next
        if (is.character(allowed)) same <- setdiff(same, allowed)
        if (length(same)) rejected <- paste(rejected, describe(same, name, i < pos), sep = "\n")
    }
    if (nzchar(rejected))
        stop(errorCondition(sprintf("Conflicts attaching package %s:\n%s", sQuote(pkg), rejected),
                            package = pkg, conflicts = issues, class = "packageConflictError"))
    if (warn && length(issues)) {
        packageStartupMessage(sprintf("\nAttaching package: %s\n", sQuote(pkg)), domain = NA)
        for (name in names(issues))
            packageStartupMessage(describe(issues[[name]], name, match(name, path) < pos), domain = NA)
    }
}

# Source packages hosted in the session filesystem have a DESCRIPTION but
# need not have a serialized package database. Listing never loads their code.
.libraryIndex <- function(lib.loc, warn.empty) {
    if (is.null(lib.loc)) lib.loc <- unique(c(.libPaths(), .Library))
    db <- matrix(character(), nrow = 0L, ncol = 3L)
    empty <- character()
    for (lib in lib.loc) {
        names <- if (dir.exists(lib)) list.files(lib) else character()
        names <- grep("^[[:alpha:]][[:alnum:].]*$", names, value = TRUE)
        found <- FALSE
        for (pkg in sort(names)) {
            path <- file.path(lib, pkg, "DESCRIPTION")
            if (!file.exists(path)) next
            fields <- tryCatch(read.dcf(path, fields = c("Package", "Title")), error = function(e) NULL)
            if (!NROW(fields) || !identical(unname(fields[1L, 1L]), pkg)) next
            title <- unname(fields[1L, 2L])
            if (is.na(title)) title <- " ** No title available ** "
            db <- rbind(db, c(pkg, lib, title))
            found <- TRUE
        }
        if (!found) empty <- c(empty, lib)
    }
    dimnames(db) <- list(NULL, c("Package", "LibPath", "Title"))
    if (warn.empty && length(empty)) {
        fmt <- if (length(empty) == 1L) "library %s contains no packages" else "libraries %s contain no packages"
        warning(sprintf(fmt, paste(sQuote(empty), collapse = ", ")))
    }
    structure(list(header = NULL, results = db, footer = NULL), class = "libraryIQR")
}

.libraryHelp <- function(name, lib.loc) {
    path <- find.package(name, lib.loc, quiet = TRUE)
    if (!length(path)) stop(sprintf("there is no package called %s", sQuote(name)))
    path <- path[1L]
    info <- vector("list", 3L)
    desc <- read.dcf(file.path(path, "DESCRIPTION"))[1L, ]
    keys <- paste0(names(desc), ":")
    info[[1L]] <- paste0(keys, strrep(" ", max(nchar(keys)) + 3L - nchar(keys)), desc)
    index <- file.path(path, "INDEX")
    if (file.exists(index)) info[[2L]] <- readLines(index)
    vignette <- file.path(path, "Meta", "vignette.rds")
    if (file.exists(vignette)) {
        v <- readRDS(vignette)
        if (is.data.frame(v) && nrow(v))
            info[[3L]] <- cbind(tools::file_path_sans_ext(basename(v$File)),
                paste0(v$Title, ifelse(nzchar(v$PDF), " (source, pdf)", " (source)")))
    }
    structure(list(name = name, path = path, info = info), class = "packageInfo")
}

library <- function(package, help, pos = 2, lib.loc = NULL, character.only = FALSE,
                    logical.return = FALSE, warn.conflicts, quietly = FALSE,
                    verbose = getOption("verbose"), mask.ok, exclude, include.only,
                    attach.required = missing(include.only)) {
    if (!missing(include.only) && !missing(exclude))
        stop("only one of 'include.only' and 'exclude' can be used", call. = FALSE)
    if (verbose && quietly)
        message("'verbose' and 'quietly' are both true; being verbose then ..")
    if (missing(package)) {
        if (missing(help)) return(.libraryIndex(lib.loc, !missing(lib.loc)))
        name <- if (character.only) help else as.character(substitute(help))
        return(.libraryHelp(name[1L], lib.loc))
    }
    pkg <- if (character.only) package else as.character(substitute(package))
    if (length(pkg) != 1L) stop("'package' must be of length 1")
    if (is.na(pkg) || pkg == "") stop("invalid package name")
    attached <- paste0("package:", pkg)
    already <- attached %in% search()
    if (already && verbose) warning(sprintf("package %s already present in search()", sQuote(pkg)))
    if (!already && is.character(pos)) {
        where <- match(pos, search())
        if (is.na(where)) {
            warning(sprintf("%s not found on search path, using pos = 2", sQuote(pos)))
            pos <- 2L
        } else pos <- where
    }
    policy <- getOption("conflicts.policy")
    if (is.character(policy))
        policy <- switch(policy,
            strict = list(error = TRUE, warn = FALSE),
            depends.ok = list(error = TRUE, generics.ok = TRUE,
                              can.mask = c("base", "methods", "utils", "grDevices", "graphics", "stats")),
            warning(sprintf("unknown conflict policy: %s", sQuote(policy)), call. = FALSE))
    if (!is.list(policy)) policy <- NULL
    if (missing(warn.conflicts)) warn.conflicts <- !isFALSE(policy$warn)
    rules <- conflictRules(pkg)
    if (missing(mask.ok)) mask.ok <- rules$mask.ok
    if (missing(exclude)) exclude <- rules$exclude
    keep <- if (missing(include.only)) NULL else as.character(include.only)
    omit <- as.character(exclude)
    if (!already && isNamespaceLoaded("methods") && pkg != "methods") {
        ns0 <- tryCatch(loadNamespace(pkg, lib.loc = lib.loc), error = function(e) NULL)
        if (!is.null(ns0))
            tryCatch(methods::cacheMetaData(ns0, TRUE), error = function(e) NULL)
    }
    res <- if (logical.return) .Internal(require(identity(pkg), lib.loc, pos, TRUE, attach.required, keep, omit))
           else .Internal(library(identity(pkg), lib.loc, pos, quietly, attach.required, keep, omit))
    if (logical.return && !res) {
        if (!quietly) warning(sprintf("there is no package called %s", sQuote(pkg)))
        return(FALSE)
    }
    if (!already && (warn.conflicts || isTRUE(policy$error))) {
        on.exit(detach(attached, character.only = TRUE))
        .libraryConflicts(pkg, attached, warn.conflicts, mask.ok, policy)
        on.exit()
    }
    if (logical.return) TRUE else invisible(res)
}

require <- function(package, lib.loc = NULL, quietly = FALSE, warn.conflicts,
                    character.only = FALSE, mask.ok, exclude, include.only,
                    attach.required = missing(include.only)) {
    if (!character.only) package <- as.character(substitute(package))
    if (paste0("package:", package) %in% search()) return(invisible(TRUE))
    if (!quietly) packageStartupMessage(sprintf("Loading required package: %s", package))
    ok <- tryCatch(library(package, lib.loc = lib.loc, character.only = TRUE,
                           logical.return = TRUE, warn.conflicts = warn.conflicts,
                           quietly = quietly, mask.ok = mask.ok, exclude = exclude,
                           include.only = include.only, attach.required = attach.required),
                   error = function(e) FALSE)
    invisible(ok)
}
