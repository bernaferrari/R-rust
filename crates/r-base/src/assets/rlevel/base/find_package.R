# GNU's find.package(package = NULL, lib.loc = NULL, quiet = FALSE, verbose = ...)
# supporting NULL (attached packages via .packages()), vector package names,
# "base", and resident built-in library roots under /rport/builtin-library.
find.package <- function(package = NULL, lib.loc = NULL, quiet = FALSE,
                         verbose = getOption("verbose"))
{
    if (is.null(package)) package <- .packages()
    if (!length(package)) return(character())
    package <- as.character(package)
    roots <- if (is.null(lib.loc)) {
        unique(c(.libPaths(), "/rport/builtin-library"))
    } else {
        as.character(lib.loc)
    }
    bad <- character()
    out <- character()
    for (pkg in package) {
        if (is.na(pkg) || !nzchar(pkg)) {
            bad <- c(bad, if (is.na(pkg)) "NA" else "")
            next
        }
        paths <- file.path(roots, pkg)
        paths <- paths[file.exists(file.path(paths, "DESCRIPTION"))]
        if (!length(paths)) {
            bad <- c(bad, pkg)
            next
        }
        out <- c(out, paths[1L])
    }
    if (length(bad) && !quiet) {
        if (length(bad) == 1L) {
            stop(sprintf("there is no package called '%s'", bad))
        } else {
            stop(sprintf("there are no packages called %s",
                         paste(sprintf("'%s'", bad), collapse = ", ")))
        }
    }
    out
}

quit <- function(save = "default", status = 0, runLast = TRUE)
    .Internal(quit(save, status, runLast))
q <- quit

.Last.sys <- function()
{
    if (isNamespaceLoaded("grDevices")) {
        tryCatch(grDevices::graphics.off(), error = function(e) NULL)
    }
}

.Device <- "null device"
.Devices <- list("null device")
options(demo.ask = "default", example.ask = "default")
