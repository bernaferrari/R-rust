# A failed open must not replace a file, including when close() cleans up
# a connection that was never successfully opened.
original <- charToRaw("unique nonempty contents")
for (name in c("file", "gzfile", "bzfile", "xzfile")) {
    create <- get(name)
    for (deferred in c(FALSE, TRUE)) {
        p <- tempfile()
        writeBin(original, p)
        handle <- NULL
        suppressWarnings(tryCatch({
            handle <- create(p, if (deferred) "" else "q")
            if (deferred) open(handle, "q")
        }, error = function(e) NULL))
        if (!is.null(handle)) suppressWarnings(try(close(handle), silent = TRUE))
        contents <- readBin(p, "raw", 1024L)
        unlink(p)
        stopifnot(identical(contents, original))
        cat(name, if (deferred) "delayed" else "direct", "preserved\n")
    }
}

# Check warning order independently of the host's localized error strings.
events <- function(expr) {
    out <- character()
    value <- tryCatch(withCallingHandlers(expr, warning = function(w) {
        out <<- c(out, "warning")
        invokeRestart("muffleWarning")
    }), error = function(e) "error")
    cat(paste(c(out, as.character(value)), collapse = " "), "\n", sep = "")
}
p <- tempfile()
events(file(p, "r"))
events(file.remove(p))
stopifnot(dir.create(p))
events(dir.create(p))
events(dir.create(p, showWarnings = FALSE))
unlink(p, recursive = TRUE)
