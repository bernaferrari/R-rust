shQuote <- function (string, type = c("sh", "csh", "cmd", "cmd2"))
{
    if (missing(type) && .Platform$OS.type == "windows")
        type <- "cmd"
    type <- match.arg(type)
    if (type == "cmd") {
        string <- gsub("(\\\\*)\"", "\\1\\1\\\\\"", string)
        string <- sub("(\\\\+)$", "\\1\\1", string)
        paste0("\"", string, "\"", recycle0 = TRUE)
    }
    else if (type == "cmd2")
        gsub("([()%!^\"<>&|])", "^\\1", string)
    else if (!any(grepl("'", string)))
        paste0("'", string, "'", recycle0 = TRUE)
    else if (type == "sh")
        paste0("\"", gsub("([\"$`\\])", "\\\\\\1", string), "\"")
    else if (!any(grepl("([$`])", string)))
        paste0("\"", gsub("([\"!\\])", "\\\\\\1", string), "\"")
    else paste0("'", gsub("'", "'\"'\"'", string, fixed = TRUE),
        "'")
}


## GNU's R.home component lattice exactly as base arranges, with rport's
## resident installation root standing in for .Internal(R.home()). The
## environment overrides keep GNU's documented R_SHARE_DIR/R_DOC_DIR/
## R_INCLUDE_DIR behavior because downstream package code probes those
## paths rather than the root itself.
R.home <- function(component = "home") {
    rh <- "/rport/R"
    switch(component,
        home = rh,
        bin = if (.Platform$OS.type == "windows" && nzchar(p <- .Platform$r_arch))
            file.path(rh, component, p) else file.path(rh, component),
        share = if (nzchar(p <- Sys.getenv("R_SHARE_DIR"))) p else file.path(rh, component),
        doc = if (nzchar(p <- Sys.getenv("R_DOC_DIR"))) p else file.path(rh, component),
        include = if (nzchar(p <- Sys.getenv("R_INCLUDE_DIR"))) p else file.path(rh, component),
        modules = if (nzchar(p <- .Platform$r_arch)) file.path(rh, component, p) else file.path(rh, component),
        file.path(rh, component)
    )
}

.standard_regexps <- function() {
    list(valid_package_name = "[[:alpha:]][[:alnum:].]*[[:alnum:]]",
         valid_package_version = "([[:digit:]]+[.-]){1,}[[:digit:]]+",
         valid_R_system_version = "[[:digit:]]+\\.[[:digit:]]+\\.[[:digit:]]+",
         valid_numeric_version = "([[:digit:]]+[.-])*[[:digit:]]+")
}

conflicts <- function(where = search(), detail = FALSE) {
    if (length(where) < 1L)
        stop("argument 'where' of length 0")
    z <- vector(length(where), mode = "list")
    names(z) <- where
    for (i in seq_along(where)) z[[i]] <- objects(pos = where[i])
    all <- unlist(z, use.names = FALSE)
    dups <- duplicated(all)
    dups <- all[dups]
    if (detail) {
        for (i in where) z[[i]] <- z[[i]][match(dups, z[[i]], 0L)]
        z[vapply(z, function(x) length(x) == 0L, NA)] <- NULL
        z
    }
    else dups
}

licence <- license <- function() {
    cat("\nThis software is distributed under the terms of the GNU General\n")
    cat("Public License, either Version 2, June 1991 or Version 3, June 2007.\n")
    cat("The terms of version 2 of the license are in a file called COPYING\nwhich you should have received with\n")
    cat("this software and which can be displayed by RShowDoc(\"COPYING\").\n")
    cat("Version 3 of the license can be displayed by RShowDoc(\"GPL-3\").\n\n")
    cat("Copies of both versions 2 and 3 of the license can be found\n")
    cat("at https://www.R-project.org/Licenses/.\n\n")
    cat("'Share and Enjoy.'\n\n")
}

contributors <- function() {
    cat("R is a project which is attempting to provide a modern piece of\n")
    cat("statistical software for the GNU suite of software.\n\n")
    cat("The current R is the result of a collaborative effort with\n")
    cat("contributions from all over the world.\n")
    invisible(NULL)
}

file.show <- function(..., header = rep("", nfiles), title = "R Information",
                      delete.file = FALSE, pager = getOption("pager"), encoding = "") {
    files <- path.expand(c(...))
    didx <- which(file.info(files)$isdir)
    if (length(didx)) {
        warning("directories are ignored")
        files <- files[-didx]
    }
    nfiles <- length(files)
    if (nfiles == 0L)
        return(invisible(NULL))
    if (is.function(pager))
        pager(files, header = header, title = title, delete.file = delete.file)
    else .Internal(file.show(files, header, title, delete.file, pager))
}

R_compiled_by <- function() .Internal(compilerVersion())

La_version <- function() .Internal(La_version())

.popath <- NA_character_

Sys.setLanguage <- function(lang, unset = "en") {
    stopifnot(is.character(lang), length(lang) == 1L,
              lang == "C" || grepl("^[a-z][a-z]", lang))
    curLang <- Sys.getenv("LANGUAGE", unset = NA)
    if (is.na(curLang) || !nzchar(curLang))
        curLang <- unset
    if (!capabilities("NLS") || is.na(.popath)) {
        warning("no natural language support or missing translations", domain = NA)
        return(invisible(structure(curLang, ok = FALSE)))
    }
    if (Sys.getlocale("LC_CTYPE") %in% c("C", "POSIX") && lang != "C") {
        warning("in a C locale: cannot set language", domain = NA)
        return(invisible(structure(curLang, ok = FALSE)))
    }
    ok <- Sys.setenv(LANGUAGE = lang)
    if (!ok)
        warning(gettextf("Sys.setenv(LANGUAGE=\"%s\") may have failed", lang), domain = NA)
    ok. <- isTRUE(bindtextdomain(NULL))
    invisible(structure(curLang, ok = ok && ok.))
}
