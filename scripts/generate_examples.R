# Run with the pinned GNU Rscript --vanilla scripts/generate_examples.R PACKAGE DIR
# DIR holds the two example files only for this operation. Other package assets
# and the manifest are never replaced here.
generate_examples <- function(package, out, limit = 256L * 1024L) {
    stopifnot(identical(as.character(getRversion()), "4.7.0"),
              identical(R.version[["svn rev"]], "90451"),
              package %in% c("methods", "utils", "tools", "grDevices",
                             "graphics", "stats", "stats4"),
              is.finite(limit), limit > 0, limit <= 256L * 1024L)
    dir.create(out, recursive = TRUE, showWarnings = FALSE)
    stage <- file.path(out, ".examples-stage")
    if (!dir.create(stage, showWarnings = FALSE))
        stop("Cannot stage examples in ", stage)
    on.exit(unlink(stage, recursive = TRUE), add = TRUE)

    aliases <- readRDS(system.file("help", "aliases.rds", package = package,
                                  mustWork = TRUE))
    topics <- names(aliases)
    index <- character()
    source <- raw()
    tmp <- file.path(stage, "example.R")
    for (doc in unique(unname(aliases))) {
        keys <- topics[unname(aliases) == doc]
        help <- do.call(utils::help, list(topic = keys[[1L]], package = package,
                                          help_type = "text"))
        stopifnot(length(help) == 1L)
        tools::Rd2ex(utils:::.getHelpFile(help), tmp)
        if (!file.exists(tmp)) next
        lines <- readLines(tmp, warn = FALSE, encoding = "UTF-8")
        unlink(tmp)
        if (!"### ** Examples" %in% lines) next
        bytes <- charToRaw(enc2utf8(paste0(paste(lines, collapse = "\n"), "\n")))
        if (length(source) + length(bytes) > limit)
            stop("Example archive exceeds ", limit, " bytes")
        stopifnot(!any(grepl("[\t\r\n]", keys)))
        index <- c(index, paste(keys, length(source), length(bytes), sep = "\t"))
        source <- c(source, bytes)
    }
    stopifnot(length(source) > 0L, length(index) > 0L)
    files <- c("examples.data", "examples.index")
    staged <- file.path(stage, files)
    packed <- memCompress(source, type = "gzip")
    writeBin(packed, staged[1L])
    writeLines(enc2utf8(index), staged[2L], useBytes = TRUE)
    stopifnot(identical(readBin(staged[1L], "raw", length(packed) + 1L), packed),
              identical(memDecompress(packed, type = "gzip"), source),
              identical(readLines(staged[2L], encoding = "UTF-8"), index))

    # Keep backups until both same-filesystem renames have succeeded.
    dest <- file.path(out, files)
    backup <- paste0(staged, ".orig")
    present <- file.exists(dest)
    stopifnot(!any(dir.exists(dest)), !any(nzchar(Sys.readlink(dest), keepNA = TRUE), na.rm = TRUE))
    if (present[1L])
        stopifnot(file.copy(dest[1L], backup[1L], copy.mode = TRUE))
    rename <- function(from, to) {
        tryCatch(suppressWarnings(file.rename(from, to)), error = function(e) FALSE)
    }
    suspendInterrupts({
        if (!rename(staged[1L], dest[1L])) stop("Cannot publish example data")
        if (!rename(staged[2L], dest[2L])) {
            restored <- if (present[1L]) rename(backup[1L], dest[1L]) else
                suppressWarnings(file.remove(dest[1L]))
            if (!restored) {
                on.exit(NULL)
                stop("Recover original payload from ", stage)
            }
            stop("Cannot publish example index")
        }
    })
}

if (sys.nframe() == 0L) {
    args <- commandArgs(TRUE)
    stopifnot(length(args) == 2L)
    generate_examples(args[[1L]], args[[2L]])
}
