# Compare the same installed GNU databases in a clean GNU and rport session.
# Set RPORT_R_ORACLE_PREFIX to the prefix from scripts/install_r_oracle.sh
# for both runners. Use RPORT_LAZY_GCTORTURE=1 on the runner under test.
# Byte-compare stdout. No package installation or writes are needed.
prefix <- Sys.getenv("RPORT_R_ORACLE_PREFIX")
if (!nzchar(prefix)) stop("set RPORT_R_ORACLE_PREFIX to the pinned GNU R installation")
root <- file.path(prefix, "lib", "R", "library")
if (!dir.exists(root)) root <- file.path(prefix, "lib64", "R", "library")
if (!dir.exists(root)) stop("missing pinned GNU R library")
check <- function(database) {
    db <- file.path(root, database)
    keys <- names(readRDS(paste0(db, ".rdx"))$variables)
    env <- new.env(parent = emptyenv())
    invisible(lazyLoad(db, env))
    stopifnot(length(keys) > 0L, length(ls(env, all.names = TRUE)) == length(keys))
    cat(database, length(keys), "\n")
    for (key in keys) cat(key, typeof(env[[key]]), "\n")
    env
}
if (Sys.getenv("RPORT_LAZY_GCTORTURE") == "1") gctorture(TRUE)
stopifnot(!"stats4" %in% loadedNamespaces())
s4 <- check("stats4/R/stats4")
stopifnot("stats4" %in% loadedNamespaces(), !"package:stats4" %in% search(),
          identical(environment(s4$mle), asNamespace("stats4")))
compiler <- check("compiler/R/compiler")
stopifnot(identical(environment(compiler$cmpfun), asNamespace("compiler")))
datasets <- check("datasets/data/Rdata")
stopifnot(identical(dim(datasets$iris), c(150L, 5L)),
          identical(dim(datasets$mtcars), c(32L, 11L)))
gctorture(FALSE)
