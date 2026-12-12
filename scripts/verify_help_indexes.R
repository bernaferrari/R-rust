# Run from the repository root with the pinned Rscript --vanilla.
# Help indexes are installed R resources, copied byte-for-byte from
# file.path(.Library, package, "help", "aliases.rds"). Verify their decoded
# names and topics since gzip versions can vary across GNU builds.
stopifnot(identical(as.character(getRversion()), "4.7.0"),
          identical(R.version[["svn rev"]], "90451"))
root <- "crates/r-base/src/assets"
for (pkg in c("base", "compiler", "datasets", "grDevices", "graphics",
              "methods", "splines", "stats", "stats4", "tools", "utils")) {
    path <- if (pkg %in% c("datasets", "methods")) root else file.path(root, "packages")
    origin <- file.path(.Library, pkg, "help", "aliases.rds")
    dest <- file.path(path, pkg, "aliases.rds")
    stopifnot(identical(readRDS(origin), readRDS(dest)))
}
# As with base/DESCRIPTION, the installed compiler/DESCRIPTION records the
# GNU build timestamp. All source metadata is independent of that field.
metadata <- function(path) {
    d <- read.dcf(path)
    d[, colnames(d) != "Built", drop = FALSE]
}
stopifnot(identical(metadata(file.path(.Library, "compiler", "DESCRIPTION")),
                    metadata(file.path(root, "packages", "compiler", "DESCRIPTION"))))
