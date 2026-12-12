# GNU's lazy databases contain file extents, not expressions. Keep one
# shared restore environment per database and embed only the extent in
# each promise so filtered-out bindings and the index can be collected.
.lazyLoadBindings <- function(vars, vals, db, envir) {
    if (!is.environment(envir)) stop("invalid 'assign.env' argument")
    if (length(vars) != length(vals)) stop("invalid lazy-load database index")
    for (i in seq_along(vars)) {
        key <- vals[[i]]
        if (!is.integer(key) || length(key) != 2L || anyNA(key) || any(key < 0L))
            stop("invalid lazy-load database key")
        expr <- substitute(lazyLoadDBfetch(KEY, datafile, compressed, envhook), list(KEY = key))
        .Internal(delayedAssign(vars[[i]], expr, db, envir))
    }
    NULL
}

lazyLoadDBexec <- function(filebase, fun, filter) {
    readRDS <- function(file) {
        con <- gzfile(file, "rb")
        on.exit(close(con))
        base::readRDS(con)
    }
    mapfile <- paste0(filebase, ".rdx")
    datafile <- paste0(filebase, ".rdb")
    map <- readRDS(mapfile)
    vars <- names(map$variables)
    compressed <- map$compressed
    env <- new.env(parent = baseenv())
    if (length(map$references)) list2env(map$references, env)
    envenv <- new.env(parent = baseenv())
    envhook <- function(n) {
        if (exists(n, envir = envenv, inherits = FALSE)) return(envenv[[n]])
        # Install the placeholder before following any edges, including
        # back-edges to this environment. A failed fetch must be retryable.
        e <- new.env(parent = baseenv())
        envenv[[n]] <- e
        on.exit(rm(list = n, envir = envenv))
        key <- env[[n]]
        ekey <- if (is.list(key)) key$eagerKey else key
        data <- lazyLoadDBfetch(ekey, datafile, compressed, envhook)
        parent.env(e) <- if (is.null(data$enclos)) emptyenv() else data$enclos
        if (length(data$bindings)) list2env(data$bindings, e)
        if (!is.null(data$attributes)) attributes(e) <- data$attributes
        if (isTRUE(data$isS4)) .Internal(setS4Object(e, TRUE, TRUE))
        if (is.list(key))
            .lazyLoadBindings(names(key$lazyKeys), key$lazyKeys, parent.env(environment()), e)
        if (isTRUE(data$locked)) lockEnvironment(e, FALSE)
        on.exit()
        e
    }
    vals <- map$variables
    if (!missing(filter)) {
        use <- filter(vars)
        vars <- vars[use]
        vals <- vals[use]
        use <- NULL
    }
    res <- fun(environment())
    map <- vars <- vals <- NULL
    res
}

lazyLoad <- function(filebase, envir = parent.frame(), filter) {
    fun <- function(db) .lazyLoadBindings(db$vars, db$vals, db, envir)
    lazyLoadDBexec(filebase, fun, filter)
}
