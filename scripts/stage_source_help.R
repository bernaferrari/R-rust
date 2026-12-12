#!/usr/bin/env Rscript
# Stage a static help/AnIndex for source packages. Never load the package
# or evaluate Rd expressions. Build and validate the index before writing.
args <- commandArgs(trailingOnly = TRUE)
if (length(args) != 1L)
    stop("usage: Rscript --vanilla scripts/stage_source_help.R PACKAGE_DIRECTORY")
root <- normalizePath(args[1L], mustWork = TRUE)
man <- file.path(root, "man")
if (!file.exists(file.path(root, "DESCRIPTION")) || !dir.exists(man) ||
    nzchar(Sys.readlink(man)))
    stop("expected a source package with a local man directory")
pages <- list.files(man, pattern = "[.]Rd$", full.names = TRUE)
if (!length(pages) || any(nzchar(Sys.readlink(pages))) || !all(file_test("-f", pages)))
    stop("expected regular man/*.Rd files")

options(warn = 2)
index <- lapply(pages, function(page) {
    rd <- tools::parse_Rd(page, encoding = "UTF-8")
    tags <- vapply(rd, attr, "", "Rd_tag")
    if (any(tags %in% c("#ifdef", "#ifndef", "\\Sexpr", "\\RdOpts")))
        stop("dynamic or conditional top-level Rd in ", page)
    aliases <- vapply(rd[tags == "\\alias"], function(x) paste0(unlist(x), collapse = ""), "")
    stem <- tools::file_path_sans_ext(basename(page))
    if (!length(aliases) || !grepl("^[A-Za-z0-9_.-]+$", stem) || stem %in% c(".", "..") ||
        any(!nzchar(aliases)) || any(grepl("[\t\r\n]", aliases)))
        stop("missing aliases or unsupported page name in ", page)
    setNames(rep(stem, length(aliases)), aliases)
})
index <- unlist(index)
if (anyDuplicated(names(index)))
    stop("duplicate Rd alias")
index <- index[order(names(index), method = "radix")]
help <- file.path(root, "help")
if (!dir.create(help, showWarnings = FALSE))
    stop("cannot create help directory (existing help is never overwritten)")
writeLines(paste(names(index), unname(index), sep = "\t"), file.path(help, "AnIndex"),
           useBytes = TRUE)
