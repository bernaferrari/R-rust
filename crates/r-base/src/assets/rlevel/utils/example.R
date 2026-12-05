# GNU's utils::example wired to rport's resident compressed examples.index /
# examples.data archives under each package's help/ directory.
example <- function(topic, package = NULL, lib.loc = NULL,
                    character.only = FALSE, give.lines = FALSE, local = FALSE,
                    type = c("console", "html"), echo = TRUE,
                    verbose = getOption("verbose"), setRNG = FALSE,
                    ask = getOption("example.ask"),
                    prompt.prefix = abbreviate(topic, 6),
                    catch.aborts = FALSE, run.dontrun = FALSE,
                    run.donttest = interactive())
{
    type <- match.arg(type)
    if (!character.only) {
        topic <- substitute(topic)
        if (!is.character(topic)) topic <- deparse(topic)[1L]
    }
    pkgpaths <- find.package(package, lib.loc, verbose = verbose)
    found_pkg <- NULL
    found_code <- NULL
    for (pkgpath in pkgpaths) {
        idx_file <- file.path(pkgpath, "help", "examples.index")
        dat_file <- file.path(pkgpath, "help", "examples.data")
        if (!file.exists(idx_file) || !file.exists(dat_file)) next
        lines <- readLines(idx_file, warn = FALSE)
        prefix <- paste0(topic, "\t")
        hit <- which(startsWith(lines, prefix))
        if (!length(hit)) next
        parts <- strsplit(lines[hit[1L]], "\t", fixed = TRUE)[[1L]]
        if (length(parts) < 3L) next
        off <- as.integer(parts[2L])
        len <- as.integer(parts[3L])
        sz <- file.info(dat_file)$size
        if (is.na(sz) || sz <= 0) next
        raw_comp <- readBin(dat_file, "raw", n = as.integer(sz))
        raw_all <- memDecompress(raw_comp, type = "gzip")
        if (off + len > length(raw_all)) next
        slice <- raw_all[seq.int(off + 1L, length.out = len)]
        found_code <- rawToChar(slice)
        found_pkg <- pkgpath
        break
    }
    if (is.null(found_code)) {
        warning(gettextf("no help found for %s", sQuote(topic)), domain = NA)
        return(invisible())
    }
    pkgname <- basename(found_pkg)
    lib <- dirname(found_pkg)
    tf <- tempfile("Rex")
    writeLines(strsplit(found_code, "\n", fixed = TRUE)[[1L]], tf)
    on.exit(unlink(tf))
    if (give.lines) return(readLines(tf, warn = FALSE))
    if (pkgname != "base" && !any(paste0("package:", pkgname) == search())) {
        library(pkgname, lib.loc = lib, character.only = TRUE)
    }
    if (!is.logical(setRNG) || setRNG) {
        if (exists(".Random.seed", envir = .GlobalEnv)) {
            oldSeed <- get(".Random.seed", envir = .GlobalEnv)
            on.exit(assign(".Random.seed", oldSeed, envir = .GlobalEnv), add = TRUE)
        } else {
            oldRNG <- RNGkind()
            on.exit(RNGkind(oldRNG[1L], oldRNG[2L], oldRNG[3L], oldRNG[4L]), add = TRUE)
        }
        if (is.logical(setRNG)) {
            RNGkind("default", "default", "default", "default")
            set.seed(1)
        } else {
            eval(setRNG)
        }
    }
    zz <- readLines(tf, warn = FALSE)
    skips <- 0L
    if (echo) {
        for (line in zz) {
            skips <- skips + 1L
            if (grepl("^### \\*\\*", line)) break
        }
    }
    if (identical(ask, "default")) {
        ask <- echo && grDevices::dev.interactive(orNone = TRUE)
    }
    if (isTRUE(ask)) {
        oldask <- if (.Device != "null device") grDevices::devAskNewPage(ask = TRUE)
                  else getOption("device.ask.default", FALSE)
        on.exit(if (.Device != "null device") grDevices::devAskNewPage(oldask), add = TRUE)
        op <- options(device.ask.default = TRUE)
        on.exit(options(op), add = TRUE)
    }
    source(tf, local = local, echo = echo,
           prompt.echo = paste0(prompt.prefix, getOption("prompt")),
           continue.echo = paste0(prompt.prefix, getOption("continue")),
           verbose = verbose, max.deparse.length = Inf, encoding = "UTF-8",
           catch.aborts = catch.aborts, skip.echo = skips, keep.source = TRUE)
}
