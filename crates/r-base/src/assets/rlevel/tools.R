# GNU's exact assert machinery verbatim from tools/R/assertCondition.R
# — the condition-capturing trio the regression corpus exercises.

assertCondition <-
    function(expr, ...,
             .exprString = .deparseTrim(substitute(expr), cutoff = 30L),
             verbose = FALSE)
{
    getConds <- function(expr) {
	conds <- list()
        withCallingHandlers(
            tryCatch(expr, error = function(e) conds <<- c(conds, list(e))),
            warning = function(w) {
                conds <<- c(conds, list(w))
                tryInvokeRestart("muffleWarning")
            },
            condition = function(cond)
                conds <<- c(conds, list(cond)))
	conds
    }
    conds <- c(...)
    .Wanted <- if(length(conds)) paste(conds, collapse = " or ")
               else "any condition"
    res <- getConds(expr)
    if(length(res)) {
	if(is.null(conds)) {
            if(verbose)
                message("assertConditon: successfully caught a condition", domain = NA)
	    invisible(res)
        }
	else {
	    ii <- vapply(res,
                         function(cond) any(class(cond) %in% conds),
                         NA)
	    if(any(ii)) {
                if(verbose) {
                    found <- unique(unlist(lapply(res[ii], function(cond)
                        class(cond)[class(cond) %in% conds])))
                    message(sprintf("assertCondition: caught %s",
                                    paste(dQuote(found), collapse =", ")), domain = NA)
                }
		invisible(res)
            }
	    else {
                .got <- unique(unlist(lapply(res, function(obj) class(obj)[[1L]])))
		stop(gettextf("Got %s in evaluating %s; wanted %s",
			      paste(.got, collapse = ", "), .exprString, .Wanted),
                     domain = NA)
            }
	}
    }
    else
	stop(gettextf("Failed to get %s in evaluating %s",
		      .Wanted, .exprString), domain = NA)
}

assertError <- function(expr, classes = "error", verbose = FALSE) {
    d.expr <- .deparseTrim(substitute(expr), cutoff = 30L)
    tryCatch(res <- assertCondition(expr, classes, .exprString = d.expr),
             error = function(e)
                 stop(gettextf("Failed to get error in evaluating %s", d.expr),
                      call. = FALSE, domain = NA)
             )
    if(verbose) {
        error <- res[vapply(res,
                            function(cond) any(match(classes, class(cond), 0L) > 0L),
                            NA)]
        message(sprintf("Asserted error: %s", error[[1L]]$message),
                domain = NA)
    }
    invisible(res)
}

assertWarning <- function(expr, classes = "warning", verbose = FALSE) {
    d.expr <- .deparseTrim(substitute(expr), cutoff = 30L)
    res <- assertCondition(expr, classes, .exprString = d.expr)
    if(any(vapply(res,
                  function(cond) "error" %in% class(cond),
                  NA)))
        stop(gettextf("Got warning in evaluating %s, but also an error", d.expr),
             domain = NA)
    if(verbose) {
        warning <- res[vapply(res,
                              function(cond) any(match(classes, class(cond), 0L) > 0L),
                              NA)]
        message(sprintf("Asserted warning: %s", warning[[1L]]$message),
                domain = NA)
    }
    invisible(res)
}

.deparseTrim <- function(expr, cutoff = 30L) {
    res <- deparse(expr)
    if(length(res) > 1) {
        if(res[[1]] == "{") {
            exprs <- sub("^[ \t]*", "", res[c(-1L, -length(res))])
            res <- paste0("{", paste(exprs, collapse = "; "), "}")
        }
        else
            res <- paste(res[[1]], " ...")
    }
    if(nchar(res) > cutoff)
        paste(substr(res, 1, cutoff), " ...")
    else
        res
}


# GNU's package_dependencies arrangement exactly — dependency specs scan
# into package names through the native scan primitive, versions and R
# entries dropping exactly as the scan lattice arranges. The strong set
# carries Depends, Imports and LinkingTo; recursion walks the closure in
# discovery order; reverse inverts the relation in row order exactly as
# the golden streams arrange.
.scan_dependency_names <- function(x) {
    if (length(x) == 0L) return(character())
    .Call(C_package_dependencies_scan, x)
}

.expand_dependency_types <- function(which) {
    strong <- c("Depends", "Imports", "LinkingTo")
    if (length(which) == 1L && which == "strong") return(strong)
    if (length(which) == 1L && which == "most") return(c(strong, "Suggests"))
    if (length(which) == 1L && which == "all") return(c(strong, "Suggests", "Enhances"))
    which
}

package_dependencies <- function(packages = NULL, db = NULL, which = "strong",
                                 recursive = FALSE, reverse = FALSE,
                                 verbose = getOption("verbose")) {
    which <- .expand_dependency_types(which)
    recursive_types <- which
    if (is.character(recursive)) {
        recursive_types <- .expand_dependency_types(recursive)
        recursive <- TRUE
    }
    # GNU frames the matrix exactly as the data.frame lattice arranges —
    # columns extracting by name through the frame arrangement.
    db <- as.data.frame(db)
    pkgs <- db[["Package"]]
    fields <- unique(c(which, recursive_types))
    parsed <- vector("list", length(fields))
    names(parsed) <- fields
    for (f in fields) {
        col <- db[[f]]
        parsed[[f]] <- lapply(col, .scan_dependency_names)
    }
    deps_by <- function(types) {
        out <- vector("list", length(pkgs))
        for (i in seq_along(pkgs)) {
            acc <- character()
            for (f in types) acc <- c(acc, parsed[[f]][[i]])
            out[[i]] <- unique(acc)
        }
        names(out) <- pkgs
        out
    }
    direct <- deps_by(which)
    recdeps <- if (identical(which, recursive_types)) direct else deps_by(recursive_types)
    invert <- function(graph) {
        inv <- vector("list", length(pkgs))
        names(inv) <- pkgs
        for (i in seq_along(pkgs)) {
            for (d in graph[[i]])
                if (d %in% names(inv))
                    inv[[d]] <- c(inv[[d]], pkgs[[i]])
        }
        inv
    }
    if (reverse) {
        direct <- invert(direct)
        recdeps <- invert(recdeps)
    }
    closure <- function(seeds) {
        seen <- seeds
        frontier <- seeds
        repeat {
            nxt <- character()
            for (pkg in frontier) {
                deps <- recdeps[[pkg]]
                if (is.null(deps)) next
                for (d in deps)
                    if (!(d %in% seen)) {
                        seen <- c(seen, d)
                        nxt <- c(nxt, d)
                    }
            }
            if (!length(nxt)) break
            frontier <- unique(nxt)
        }
        seen
    }
    result <- vector("list", length(packages))
    names(result) <- packages
    for (i in seq_along(packages)) {
        pkg <- packages[[i]]
        if (!(pkg %in% names(direct))) {
            result[i] <- list(NULL)
            next
        }
        deps <- direct[[pkg]]
        result[[i]] <- if (recursive) closure(deps) else deps
    }
    result
}

## GNU's file_ext verbatim exactly as tools/R/utils.R arranges.
file_ext <- function(x) {
    x <- as.character(x)
    if (!length(x))
        return(character())
    ifelse(grepl("^(.*[^.]+.*)[.]([[:alnum:]]+)$", basename(x)),
        sub(".*[.]([[:alnum:]]+)$", "\\1", x), "")
}

## GNU's file_path_sans_ext verbatim exactly as tools/R/utils.R arranges.
file_path_sans_ext <- function(x, compression = FALSE) {
    x <- as.character(x)
    if (!length(x))
        return(character())
    if (compression)
        x <- sub("[.](gz|bz2|xz)$", "", x)
    ifelse(grepl("^(.*[^.]+.*)[.]([[:alnum:]]+)$", basename(x)),
        sub("[.]([[:alnum:]]+)$", "", x), x)
}

## GNU's md5sum verbatim exactly as tools/R/md5.R arranges — the files
## and bytes arguments mutually exclusive, the raw-buffer branch hashing
## in memory exactly as the registered routine arranges.
md5sum <- function(files, bytes) {
    if (!missing(files) && !missing(bytes))
        stop("'files' and 'bytes' are mutually exclusive")
    if (!missing(bytes)) {
        if (!is.raw(bytes)) stop("'bytes' must be a raw vector")
        .Call(C_Rmd5, bytes)
    } else {
        files <- path.expand(files)
        structure(.Call(C_Rmd5, files), names=files)
    }
}

## GNU's sha256sum verbatim exactly as tools/R/sha256.R arranges.
sha256sum <- function(files, bytes) {
    if (!missing(files) && !missing(bytes))
        stop("'files' and 'bytes' are mutually exclusive")
    if (!missing(bytes)) {
        if (!is.raw(bytes)) stop("'bytes' must be a raw vector")
        .Call(C_Rsha256, bytes)
    } else {
        files <- path.expand(files)
        structure(.Call(C_Rsha256, files), names=files)
    }
}

## Pinned tools/R/Rd2HTML.R with its two native pipes expanded.
rdfragment2text <- function (rd, html = TRUE)
{
    if (html) {
        s <- trimws(utils::capture.output(Rd2HTML(rd, fragment = TRUE)))
        i <- which(startsWith(s, "<p>") & !endsWith(s, "</p>"))
        if (length(i)) {
            z <- s[i]
            j <- which((lengths(gregexpr("</?p>", z))%%2L) >
                0L)
            if (length(j))
                s[i[j]] <- paste0(z[j], "</p>")
        }
        paste(s, collapse = "\n")
    }
    else (trimws(paste(utils::capture.output(Rd2txt(rd, fragment = TRUE)),
        collapse = "\n")))
}

## GNU tools/R/Rd.R with a fallback for installed snapshots.
Rd_db <-
function(package, dir, lib.loc = NULL, stages = "build")
{
    ## Build an Rd 'data base' from an installed package or the unpacked
    ## package sources as a list containing the parsed Rd objects.

    ## <NOTE>
    ## We actually also process platform conditionals.
    ## If this was to be changed, we could also need to arrange that Rd
    ## objects in *all* platform specific subdirectories are included.
    ## </NOTE>

    ## Argument handling.
    if(!missing(package)) {
        if(length(package) != 1L)
            stop("argument 'package' must be of length 1")
        dir <- find.package(package, lib.loc)
        ## For an installed package, we have (even when there are no help pages)
        ## help/package.rd[bx]
        ##    with a DB of the parsed (and platform processed, see above) Rd objects.
        db_file <- file.path(dir, "help", package)
        if(file_test("-f", paste0(db_file, ".rdx"))) {
            db <- fetchRdDB(db_file)
            pathfile <- file.path(dir, "help", "paths.rds")
            if(file.exists(pathfile)) {
                paths <- readRDS(pathfile)
                if(!is.null(first <- attr(paths, "first")))
                    paths <- substring(paths, first)
                names(db) <- paths
            }
        } else if(identical(dir, file.path(.Library, package)) &&
                  file.exists(snapshot <- file.path(dir, "help", "Rd-lazy.rds"))) {
            db <- structure(readRDS(snapshot), class = "Rd_archive")
        } else if(identical(dir, file.path(.Library, package)) &&
                  file.exists(snapshot <- file.path(dir, "help", "Rd.rds"))) {
            db <- lapply(readRDS(snapshot), unserialize)
        } else
            stop(sprintf("installed help of package %s is corrupt",
                         sQuote(package)), domain = NA)
    }
    else {
        if(missing(dir))
            stop("you must specify 'package' or 'dir'")
        ## Using sources from directory @code{dir} ...
        if(!dir.exists(dir))
            stop(gettextf("directory '%s' does not exist", dir),
                 domain = NA)
        else
            dir <- file_path_as_absolute(dir)
        built_file <- file.path(dir, "build", "partial.rdb")
        later_file <- file.path(dir, "build", "stage23.rdb")
        db <- .build_Rd_db(dir,
                           stages = stages,
                           built_file = built_file,
                           later_file = later_file)
        if(length(db)) {
            first <- nchar(file.path(dir, "man")) + 2L
            names(db) <- substring(names(db), first)
        }
    }

    db
}

# Re-initialize the JSS bibstyle so closures constructed by `label(..., style = plain)`
# capture live promises rather than the unforced `plain` symbol baked into tools.rdb.
if (exists("bibstyle", envir = environment(), inherits = FALSE) &&
    exists("make_bibstyle_JSS", envir = environment(), inherits = FALSE)) {
    bibstyle("JSS", .init = TRUE)
}
