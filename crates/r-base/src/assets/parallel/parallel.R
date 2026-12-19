.__NAMESPACE__. <- new.env(parent = baseenv())
.__NAMESPACE__.$spec <- c(name = "parallel", version = as.character(getRversion()))

.parallelState <- new.env(parent = emptyenv())
.parallelState$defaultCluster <- NULL
.parallelState$defaultType <- "PSOCK"
.parallelState$clusterTypes <- new.env(parent = emptyenv())
.parallelState$nextPid <- 10000L
.parallelState$mcStream <- NULL

detectCores <- function(all.tests = FALSE, logical = TRUE) {
    .Internal(rportDetectCores(all.tests, logical))
}

nextRNGStream <- function(seed) {
    .Internal(rportNextRngStream(seed, FALSE))
}

nextRNGSubStream <- function(seed) {
    .Internal(rportNextRngStream(seed, TRUE))
}

mc.reset.stream <- function() {
    if (RNGkind()[1L] == "L'Ecuyer-CMRG") {
        if (!exists(".Random.seed", envir = .GlobalEnv, inherits = FALSE)) {
            runif(1L)
        }
        .parallelState$mcStream <- get(".Random.seed", envir = .GlobalEnv, inherits = FALSE)
    }
    invisible(NULL)
}

mcaffinity <- function(affinity = NULL) {
    if (!is.null(affinity)) {
        return(invisible(as.integer(affinity)))
    }
    seq_len(detectCores())
}

splitIndices <- function(nx, ncl) {
    i <- seq_len(nx)
    if (ncl == 0L) list()
    else if (ncl == 1L || nx == 1L) list(i)
    else {
        fuzz <- min((nx - 1L) / 1000, 0.4 * nx / ncl)
        breaks <- seq(1 - fuzz, nx + fuzz, length.out = ncl + 1L)
        structure(split(i, cut(i, breaks)), names = NULL)
    }
}

.checkCluster <- function(cl) {
    if (is.null(cl)) {
        cl <- getDefaultCluster()
    }
    if (!inherits(cl, "cluster")) {
        stop("not a valid cluster")
    }
    cl
}

.makeNode <- function(rank, type = "PSOCK") {
    node <- new.env(parent = emptyenv())
    node$rank <- as.integer(rank)
    node$env <- new.env(parent = .GlobalEnv)
    node$queue <- list()
    node$closed <- FALSE
    node$type <- type
    class(node) <- c("SOCKnode", "clusterNode")
    node
}

makePSOCKcluster <- function(names, ...) {
    if (is.numeric(names)) {
        n <- as.integer(names[1L])
        if (is.na(n) || n < 1L) stop("numeric 'names' must be >= 1")
        names <- rep.int("localhost", n)
    } else if (is.character(names)) {
        if (!length(names)) stop("'names' must be non-empty")
    } else {
        stop("invalid 'names' argument")
    }
    cl <- lapply(seq_along(names), function(i) .makeNode(i, "PSOCK"))
    class(cl) <- c("SOCKcluster", "cluster")
    cl
}

makeForkCluster <- function(nnodes = getOption("mc.cores", 2L), ...) {
    n <- as.integer(nnodes[1L])
    if (is.na(n) || n < 1L) stop("numeric 'nnodes' must be >= 1")
    cl <- lapply(seq_len(n), function(i) {
        node <- .makeNode(i, "FORK")
        node$env <- new.env(parent = .GlobalEnv)
        node
    })
    class(cl) <- c("SOCKcluster", "cluster")
    cl
}

registerClusterType <- function(type, starter, make.default = FALSE) {
    if (!is.character(type) || length(type) != 1L || !nzchar(type)) {
        stop("'type' must be a non-empty character string")
    }
    if (!is.function(starter)) {
        stop("'starter' must be a function")
    }
    assign(type, starter, envir = .parallelState$clusterTypes)
    if (isTRUE(make.default)) {
        .parallelState$defaultType <- type
    }
    invisible(NULL)
}

makeCluster <- function(spec, type = .parallelState$defaultType, ...) {
    if (exists(type, envir = .parallelState$clusterTypes, inherits = FALSE)) {
        starter <- get(type, envir = .parallelState$clusterTypes, inherits = FALSE)
        return(starter(spec, ...))
    }
    switch(type,
        PSOCK = , SOCK = makePSOCKcluster(spec, ...),
        FORK = makeForkCluster(spec, ...),
        stop(gettextf("unknown cluster type: '%s'", type), domain = NA)
    )
}

closeNode <- function(node) {
    if (is.environment(node)) {
        node$closed <- TRUE
        node$queue <- list()
    }
    invisible(NULL)
}

stopCluster <- function(cl = NULL) {
    cl <- .checkCluster(cl)
    for (node in cl) closeNode(node)
    if (identical(cl, .parallelState$defaultCluster)) {
        .parallelState$defaultCluster <- NULL
    }
    invisible(NULL)
}

setDefaultCluster <- function(cl = NULL) {
    if (!is.null(cl) && !inherits(cl, "cluster")) {
        stop("not a valid cluster")
    }
    old <- .parallelState$defaultCluster
    .parallelState$defaultCluster <- cl
    invisible(old)
}

getDefaultCluster <- function() {
    cl <- .parallelState$defaultCluster
    if (is.null(cl)) {
        stop("no cluster 'cl' supplied and none is registered")
    }
    cl
}

sendData <- function(node, data) {
    if (!is.environment(node) || isTRUE(node$closed)) {
        stop("invalid or closed cluster node")
    }
    node$queue <- c(node$queue, list(data))
    invisible(NULL)
}

recvData <- function(node) {
    if (!is.environment(node) || isTRUE(node$closed)) {
        stop("invalid or closed cluster node")
    }
    if (!length(node$queue)) {
        stop("no data available on cluster node")
    }
    val <- node$queue[[1L]]
    node$queue <- node$queue[-1L]
    val
}

recvOneData <- function(cl) {
    cl <- .checkCluster(cl)
    for (i in seq_along(cl)) {
        if (length(cl[[i]]$queue)) {
            return(list(node = i, value = recvData(cl[[i]])))
        }
    }
    stop("no data available on any cluster node")
}

.evalInNode <- function(node, expr) {
    if (exists(".Random.seed", envir = node$env, inherits = FALSE)) {
        old_has <- exists(".Random.seed", envir = .GlobalEnv, inherits = FALSE)
        old_seed <- if (old_has) get(".Random.seed", envir = .GlobalEnv, inherits = FALSE) else NULL
        assign(".Random.seed", get(".Random.seed", envir = node$env, inherits = FALSE), envir = .GlobalEnv)
        on.exit({
            if (exists(".Random.seed", envir = .GlobalEnv, inherits = FALSE)) {
                assign(".Random.seed", get(".Random.seed", envir = .GlobalEnv, inherits = FALSE), envir = node$env)
            }
            if (old_has) {
                assign(".Random.seed", old_seed, envir = .GlobalEnv)
            } else if (exists(".Random.seed", envir = .GlobalEnv, inherits = FALSE)) {
                rm(".Random.seed", envir = .GlobalEnv)
            }
        }, add = TRUE)
    }
    eval(expr, envir = node$env)
}

.callInNode <- function(node, fun, args) {
    if (is.character(fun)) fun <- match.fun(fun)
    if (is.function(fun) && identical(environment(fun), .GlobalEnv)) {
        environment(fun) <- node$env
    }
    .evalInNode(node, as.call(c(list(fun), lapply(args, function(a) call("quote", a)))))
}

clusterSplit <- function(cl = NULL, seq) {
    cl <- .checkCluster(cl)
    lapply(splitIndices(length(seq), length(cl)), function(i) seq[i])
}

clusterCall <- function(cl = NULL, fun, ...) {
    cl <- .checkCluster(cl)
    args <- list(...)
    lapply(cl, function(node) .callInNode(node, fun, args))
}

clusterEvalQ <- function(cl = NULL, expr) {
    cl <- .checkCluster(cl)
    qexpr <- substitute(expr)
    lapply(cl, function(node) .evalInNode(node, qexpr))
}

clusterExport <- function(cl = NULL, varlist, envir = .GlobalEnv) {
    cl <- .checkCluster(cl)
    for (name in varlist) {
        val <- get(name, envir = envir)
        for (node in cl) {
            assign(name, val, envir = node$env)
        }
    }
    invisible(NULL)
}

clusterSetRNGStream <- function(cl = NULL, iseed = NULL) {
    cl <- .checkCluster(cl)
    oldseed <- if (exists(".Random.seed", envir = .GlobalEnv, inherits = FALSE)) {
        get(".Random.seed", envir = .GlobalEnv, inherits = FALSE)
    } else {
        NULL
    }
    RNGkind("L'Ecuyer-CMRG")
    if (!is.null(iseed)) {
        set.seed(iseed)
    } else if (!exists(".Random.seed", envir = .GlobalEnv, inherits = FALSE)) {
        runif(1L)
    }
    seed <- get(".Random.seed", envir = .GlobalEnv, inherits = FALSE)
    for (i in seq_along(cl)) {
        seed <- nextRNGStream(seed)
        assign(".Random.seed", seed, envir = cl[[i]]$env)
    }
    if (!is.null(oldseed)) {
        assign(".Random.seed", oldseed, envir = .GlobalEnv)
    }
    invisible(NULL)
}

clusterApply <- function(cl = NULL, x, fun, ...) {
    cl <- .checkCluster(cl)
    n <- length(x)
    p <- length(cl)
    if (n == 0L || p == 0L) return(list())
    extra <- list(...)
    res <- vector("list", n)
    for (i in seq_len(n)) {
        node <- cl[[((i - 1L) %% p) + 1L]]
        res[[i]] <- .callInNode(node, fun, c(list(x[[i]]), extra))
    }
    res
}

clusterApplyLB <- function(cl = NULL, x, fun, ...) {
    clusterApply(cl = cl, x = x, fun = fun, ...)
}

clusterMap <- function(cl = NULL, fun, ..., MoreArgs = NULL, RECYCLE = TRUE,
                       SIMPLIFY = FALSE, USE.NAMES = TRUE,
                       .scheduling = c("static", "dynamic")) {
    cl <- .checkCluster(cl)
    match.arg(.scheduling)
    dots <- list(...)
    if (!length(dots)) return(list())
    lens <- lengths(dots)
    if (any(lens == 0L)) return(list())
    n <- max(lens)
    if (!isTRUE(RECYCLE) && any(lens != n)) {
        stop("all arguments must have the same length when RECYCLE is FALSE")
    }
    p <- length(cl)
    res <- vector("list", n)
    for (i in seq_len(n)) {
        node <- cl[[((i - 1L) %% p) + 1L]]
        args <- lapply(seq_along(dots), function(k) {
            dots[[k]][[((i - 1L) %% lens[[k]]) + 1L]]
        })
        if (!is.null(MoreArgs)) args <- c(args, MoreArgs)
        res[[i]] <- .callInNode(node, fun, args)
    }
    if (USE.NAMES && length(dots) >= 1L) {
        first <- dots[[1L]]
        nms <- if (!is.null(names(first))) names(first) else if (is.character(first)) first else NULL
        if (!is.null(nms)) names(res) <- rep_len(nms, n)
    }
    if (isTRUE(SIMPLIFY) && length(res)) {
        simplify2array(res)
    } else {
        res
    }
}

parLapply <- function(cl = NULL, X, fun, ..., chunk.size = NULL) {
    cl <- .checkCluster(cl)
    X <- as.list(X)
    if (!length(X)) return(list())
    extra <- list(...)
    p <- length(cl)
    nchunks <- if (is.null(chunk.size)) p else max(1L, as.integer(ceiling(length(X) / chunk.size)))
    idx <- splitIndices(length(X), min(length(X), nchunks))
    res <- vector("list", length(X))
    for (k in seq_along(idx)) {
        node <- cl[[((k - 1L) %% p) + 1L]]
        for (i in idx[[k]]) {
            res[[i]] <- .callInNode(node, fun, c(list(X[[i]]), extra))
        }
    }
    names(res) <- names(X)
    res
}

parLapplyLB <- function(cl = NULL, X, fun, ..., chunk.size = NULL) {
    parLapply(cl = cl, X = X, fun = fun, ..., chunk.size = chunk.size)
}

parSapply <- function(cl = NULL, X, FUN, ..., simplify = TRUE, USE.NAMES = TRUE,
                      chunk.size = NULL) {
    FUN <- match.fun(FUN)
    answer <- parLapply(cl = cl, X = as.list(X), fun = FUN, ..., chunk.size = chunk.size)
    if (USE.NAMES && is.character(X) && is.null(names(answer))) {
        names(answer) <- X
    }
    if (!isFALSE(simplify) && length(answer)) {
        simplify2array(answer, higher = (simplify == "array"))
    } else {
        answer
    }
}

parSapplyLB <- function(cl = NULL, X, FUN, ..., simplify = TRUE, USE.NAMES = TRUE,
                        chunk.size = NULL) {
    parSapply(cl = cl, X = X, FUN = FUN, ..., simplify = simplify,
              USE.NAMES = USE.NAMES, chunk.size = chunk.size)
}

parApply <- function(cl = NULL, X, MARGIN, FUN, ..., chunk.size = NULL) {
    cl <- .checkCluster(cl)
    FUN <- match.fun(FUN)
    apply(X, MARGIN, FUN, ...)
}

parRapply <- function(cl = NULL, x, FUN, ..., chunk.size = NULL) {
    cl <- .checkCluster(cl)
    FUN <- match.fun(FUN)
    apply(x, 1L, FUN, ...)
}

parCapply <- function(cl = NULL, x, FUN, ..., chunk.size = NULL) {
    cl <- .checkCluster(cl)
    FUN <- match.fun(FUN)
    apply(x, 2L, FUN, ...)
}

mclapply <- function(X, FUN, ..., mc.preschedule = TRUE, mc.set.seed = TRUE,
                     mc.silent = FALSE, mc.cores = getOption("mc.cores", 2L),
                     mc.cleanup = TRUE, mc.allow.recursive = TRUE,
                     affinity.list = NULL) {
    cores <- as.integer(mc.cores)
    if (is.na(cores) || cores < 1L) {
        stop("'mc.cores' must be >= 1")
    }
    if (!is.vector(X) || is.object(X)) {
        X <- as.list(X)
    }
    lapply(X, FUN, ...)
}

mcmapply <- function(FUN, ..., MoreArgs = NULL, SIMPLIFY = TRUE, USE.NAMES = TRUE,
                     mc.preschedule = TRUE, mc.set.seed = TRUE, mc.silent = FALSE,
                     mc.cores = getOption("mc.cores", 2L), mc.cleanup = TRUE,
                     affinity.list = NULL) {
    cores <- as.integer(mc.cores)
    if (is.na(cores) || cores < 1L) {
        stop("'mc.cores' must be >= 1")
    }
    mapply(FUN = FUN, ..., MoreArgs = MoreArgs, SIMPLIFY = SIMPLIFY, USE.NAMES = USE.NAMES)
}

mcMap <- function(f, ...) {
    Map(f, ...)
}

pvec <- function(v, FUN, ..., mc.set.seed = TRUE, mc.silent = FALSE,
                 mc.cores = getOption("mc.cores", 2L), mc.cleanup = TRUE) {
    if (!is.vector(v)) {
        stop("'v' must be a vector")
    }
    cores <- as.integer(mc.cores)
    if (is.na(cores) || cores < 1L) {
        stop("'mc.cores' must be >= 1")
    }
    FUN(v, ...)
}

mcparallel <- function(expr, name, mc.set.seed = TRUE, silent = FALSE,
                       mc.affinity = NULL, mc.interactive = FALSE,
                       detached = FALSE) {
    pid <- .parallelState$nextPid
    .parallelState$nextPid <- pid + 1L
    val <- try(eval(substitute(expr), envir = parent.frame()), silent = isTRUE(silent))
    job <- list(pid = pid, fd = integer(0L), value = val)
    if (!missing(name) && !is.null(name)) {
        job$name <- as.character(name)[1L]
    }
    class(job) <- c("parallelJob", "childProcess", "process")
    job
}

mccollect <- function(jobs, wait = TRUE, timeout = 0, intermediate = FALSE) {
    if (missing(jobs) || is.null(jobs)) return(NULL)
    if (inherits(jobs, "process")) jobs <- list(jobs)
    res <- lapply(jobs, function(j) {
        if (inherits(j, "process")) j$value else NULL
    })
    nms <- vapply(jobs, function(j) {
        if (inherits(j, "process")) {
            if (!is.null(j$name)) j$name else as.character(j$pid)
        } else {
            ""
        }
    }, character(1L))
    names(res) <- nms
    res
}
