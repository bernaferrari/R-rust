# Force a bundled closure defined in another namespace before naming its owner.
local({
    method <- get("print.bitstring", envir = asNamespace("utils"), inherits = FALSE)
    stopifnot(is.function(method), identical(environment(method), asNamespace("tools")),
              identical(method, tools::.print.via.format))
})
# GNU load.R and saveload.c. Each file and connection is local to this probe.
local({
    f <- tempfile()
    on.exit(unlink(f))
    x <- 1.25
    y <- 2L
    stopifnot(exists("save.image", baseenv()))
    err <- function(expr) tryCatch(expr, error = conditionMessage)
    saveRDS(list(a = 1), f, compress = FALSE)
    dput(suppressWarnings(err(load(f))))
    for (codec in c("gzip", "bzip2", "xz")) {
        save(x, file = f, compress = codec)
        dput(as.integer(readBin(f, "raw", 3L)))
        target <- new.env(parent = emptyenv())
        stopifnot(identical(load(f, envir = target), "x"), identical(target$x, x))
    }
    dput(err(save(x, file = f, ascii = NA)))
    op <- options(save.defaults = list(compress = FALSE, version = 2L))
    save(x, file = f)
    options(op)
    dput(rawToChar(readBin(f, "raw", 7L)))
    for (flag in c(FALSE, TRUE)) {
        source <- new.env()
        counter <- new.env()
        counter$n <- 0L
        delayedAssign("q", { counter$n <- counter$n + 1L; 42L }, assign.env = source)
        save(list = "q", envir = source, file = f, eval.promises = flag)
        dput(counter$n)
    }
    con <- rawConnection(raw(), "wb")
    save(x, file = con)
    bytes <- rawConnectionValue(con)
    close(con)
    dput(rawToChar(bytes[1:5]))
    save(x, y, file = f)
    input <- gzfile(f, "rb")
    target <- new.env(parent = emptyenv())
    dput(load(input, envir = target, verbose = TRUE))
    close(input)
    dput(list(target$x, target$y))
    con <- textConnection("out", "w", local = TRUE)
    invisible(serialize(x, con))
    close(con)
    dput(head(out, 2L))
    dput(err(save(x, file = f, version = 4)))
    for (obj in list(list(a = 1L), list(1L), 1L)) {
        writeBin(c(charToRaw("RDX3\n"), serialize(obj, NULL)), f)
        target <- new.env(parent = emptyenv())
        dput(err(load(f, envir = target)))
        dput(target$a)
    }
})
local({
    for (hash in c(FALSE, TRUE)) {
        env <- new.env(parent = emptyenv(), hash = hash)
        env$unlocked <- 1L
        env$locked <- 2L
        lockBinding("locked", env)
        lockEnvironment(env, FALSE)
        dest <- unserialize(serialize(env, NULL))
        dput(c(environmentIsLocked(dest), bindingIsLocked("locked", dest),
               bindingIsLocked("unlocked", dest)))
    }
    tiny <- c(5e-324, -5e-324, .Machine$double.xmin / 2, .Machine$double.xmin)
    dput(identical(unserialize(serialize(tiny, NULL, ascii = NA)), tiny))
    dput(identical(serialize(1L, NULL, xdr = FALSE)[3:6], writeBin(3L, raw())))
    # Legacy CHARSXP has an attribute item. The next string still follows it.
    stream <- charToRaw("A\n2\n263936\n131840\n16\n2\n262665\n1\na\n254\n262153\n1\nb\n")
    dput(unserialize(stream))
})
local({
    err <- function(x) tryCatch(x, error = conditionMessage)
    for (ascii in c(FALSE, TRUE)) {
        con <- rawConnection(serialize(42L, NULL, version = 2L, ascii = ascii), "rb")
        info <- infoRDS(con)
        for (name in names(info)) dput(c(name, info[[name]]))
        close(con)
    }
    # Version 3 records the writer locale. Use a fixed GNU header on every host.
    con <- rawConnection(charToRaw("A\n3\n263936\n197888\n5\nUTF-8\n"), "rb")
    info <- infoRDS(con)
    for (name in names(info)) dput(c(name, info[[name]]))
    close(con)
    raw <- serialize(1L, NULL)
    raw[6] <- as.raw(4L)
    dput(err(unserialize(raw)))
    raw[11:14] <- as.raw(rep(255,4L))
    dput(err(unserialize(raw)))
    raw <- serialize(.Primitive("abs"),NULL)
    raw[(length(raw)-2L):length(raw)] <- charToRaw("zzz")
    withCallingHandlers(dput(unserialize(raw)), warning=function(w) {
        dput(conditionMessage(w))
        invokeRestart("muffleWarning")
    })
    promise <- charToRaw("A\n2\n263936\n131840\n5\n252\n13\n1\n1\n")
    dput(err(unserialize(promise)))
})
local({
    for (enc in c("ISO-8859-1", "latin1", "CP1252")) {
        bytes <- charToRaw(sprintf("A\n3\n263936\n197888\n%d\n%s\n16\n1\n9\n1\n\\351\n", nchar(enc), enc))
        value <- suppressWarnings(unserialize(bytes))
        dput(list(Encoding(value), as.integer(charToRaw(value))))
    }
    defaulted <- function(x = 42L) {
        force(x)
        e <- environment()
        evalq(missing(x), unserialize(serialize(e, NULL)))
    }
    dput(c(defaulted(), defaulted(1L)))
    # Pinned GNU compiler::cmpfun(function(x) x + 1), v2 ASCII, version word 12 -> 43.
    bytes <- charToRaw("A\n2\n263936\n131840\n1027\n253\n1026\n1\n262153\n1\nx\n251\n254\n21\n1\n13\n8\n43\n20\n1\n16\n2\n44\n0\n1\n4\n6\n254\n0\n1\n262153\n1\n+\n2\n254\n0\n511\n2\n254\n0\n14\n1\n1\n0\n254\n1\n511\n14\n14\n1\n1\n13\n781\n8\nNA\n1\n1\n2\n2\n0\n0\n0\n1026\n1\n262153\n5\nclass\n16\n1\n262153\n16\nexpressionsIndex\n254\n")
    f <- unserialize(bytes)
    dput(f(4))
    dput(tryCatch(compiler::disassemble(f), error = conditionMessage))
})
local({
    env <- as.environment("package:stats")
    through <- withCallingHandlers(serialize(env, NULL), warning = function(w) {
        dput(conditionMessage(w))
        invokeRestart("muffleWarning")
    })
    dput(identical(env, unserialize(through)))
    dput(identical(asNamespace("stats"), unserialize(serialize(asNamespace("stats"), NULL))))
    e <- new.env(parent = emptyenv())
    f <- new.env(parent = emptyenv())
    e$x <- 1L
    dest <- new.env(parent = emptyenv())
    n <- 0L
    who <- function(obj) {
        n <<- n + 1L
        if (identical(obj, e)) c("target", "object")
    }
    payload <- serialize(list(e, e, f, f, globalenv(), baseenv(), emptyenv()), NULL, refhook = who)
    dput(n)
    decoded <- unserialize(payload, refhook = function(keys) {
        stopifnot(identical(keys, c("target", "object")))
        invisible(gc())
        stopifnot(length(payload) > 0L)
        dest
    })
    dput(c(identical(decoded[[1]], dest), identical(decoded[[1]], decoded[[2]]),
           identical(decoded[[3]], decoded[[4]]), !identical(decoded[[3]], dest)))
    dput(tryCatch(unserialize(payload), error = conditionMessage))
    dput(tryCatch(unserialize(payload, refhook = function(keys) stop("restore error")), error = conditionMessage))
    dput(tryCatch(serialize(e, NULL, refhook = function(x) stop("write error")), error = conditionMessage))
    for (bad in list(1L, character())) {
        dput(tryCatch({serialize(e, NULL, refhook = function(x) bad); FALSE}, error = function(e) TRUE))
    }
    file <- tempfile()
    on.exit(unlink(file))
    saveRDS(e, file, refhook = who)
    dput(identical(readRDS(file, refhook = function(keys) dest), dest))
    for (ascii in c(FALSE, TRUE)) for (version in 2:3) {
        bytes <- serialize(e, NULL, ascii = ascii, version = version, refhook = who)
        con <- rawConnection(bytes, "rb")
        result <- unserialize(con, refhook = function(keys) {
            stopifnot(isOpen(con))
            unserialize(serialize(keys, NULL))
        })
        close(con)
        dput(result)
    }
})
local({
    for (x in list(as.double(4:1), as.double(1:10000), as.double(-3:4),
                   as.double(c(4L, 3L, 2L, 1L)), c(2, 3, 4), 1.5:10.5)) {
        encoded <- serialize(x, NULL)
        restored <- unserialize(encoded)
        # Compare payload lengths independently of the writer's locale name.
        dput(c(length(encoded) - length(serialize(numeric(), NULL)), identical(restored, x), identical(encoded, serialize(restored, NULL))))
    }
    x <- as.double(1:30)
    x[3] <- 7
    dput(unserialize(serialize(x, NULL))[3])
})
local({
    library_info <- library()
    dput(c(class(library_info), colnames(library_info$results)))
    dput(any(library_info$results[, "Package"] == "stats"))
    dput(library(stats, logical.return = TRUE))
    dput(getNamespaceInfo("stats", "exports")$sd)
    dput("sd" %in% getNamespaceExports("stats"))
    dput(require("rport_pkg_nonexistent", quietly = TRUE))
    old <- .libPaths()
    f <- tempfile()
    on.exit(unlink(f))
    .libPaths(c(tempdir(), tempdir(), f))
    dput(c(length(.libPaths()) > 1L, sum(.libPaths() == normalizePath(tempdir())) == 1L,
           !(f %in% .libPaths())))
    .libPaths(old)
    catalog <- data(package = "datasets")
    dput(c(class(catalog), colnames(catalog$results)))
    dput(any(catalog$results[, "Item"] == "iris"))
    save(list = c("median", "sd"), envir = asNamespace("stats"), file = f, eval.promises = FALSE)
    restored <- new.env()
    dput(load(f, envir = restored))
    dput(restored$median(1:5))
})
local({
    f <- tempfile()
    on.exit(unlink(f))
    save.image(file = f)
    dput(file.exists(f))
    dput(suppressPackageStartupMessages(withCallingHandlers(require("rport_pkg_nonexistent"), warning = function(w) {
        dput(grepl("rport_pkg_nonexistent", conditionMessage(w), fixed = TRUE))
        invokeRestart("muffleWarning")
    })))
    e <- new.env(parent = emptyenv())
    makeActiveBinding("z", function() 42L, e)
    a <- unserialize(serialize(e, NULL))
    dput(c(bindingIsActive("z", a), identical(a$z, 42L)))
    dput(length(serialize(1:1000000, NULL)) - length(serialize(integer(), NULL)))
})
local({
    stream <- serialize(list(x = .Primitive("abs"), y = 2L), NULL, ascii = TRUE)
    stream <- charToRaw(sub("abs", "zzz", rawToChar(stream), fixed = TRUE))
    con <- rawConnection(c(charToRaw("RDA3\n"), stream), "rb")
    on.exit(close(con))
    restored <- new.env()
    withCallingHandlers(dput(tryCatch(load(con, envir = restored), error = conditionMessage)),
        warning = function(w) {
            dput(conditionMessage(w))
            stopifnot(isOpen(con))
            invokeRestart("muffleWarning")
        })
    dput(list(restored$x, restored$y))
})
local({
    e <- as.environment("package:stats")
    f <- tempfile()
    on.exit(unlink(f))
    withCallingHandlers({
        save(e, file = f)
        x <- new.env(parent = emptyenv())
        dput(load(f, envir = x))
        dput(identical(x$e, e))
        invisible(serialize(new.env(), NULL, refhook = function(x) c(key = "name")))
    }, warning = function(w) {
        dput(conditionMessage(w))
        invokeRestart("muffleWarning")
    })
})
