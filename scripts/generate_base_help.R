# Generate the full installed base help database from the pinned GNU R.
# Run from the repository root with Rscript --vanilla scripts/generate_base_help.R.
stopifnot(identical(as.character(getRversion()), "4.7.0"),
          identical(R.version[["svn rev"]], "90451"))
db <- tools::Rd_db("base")
stopifnot(length(db) == 446L, !anyDuplicated(names(db)))
for (topic in names(db)) {
    doc <- db[[topic]]
    stopifnot(inherits(doc, "Rd"))
    # Source references in installed help otherwise expose the builder's
    # private temporary directory. Retain the path in the GNU source tree.
    path <- file.path("src", "library", "base", "man", topic)
    attr(doc, "Rdfile") <- path
    src <- attr(attr(doc, "srcref"), "srcfile")
    stopifnot(is.environment(src))
    src$filename <- path
    src$wd <- "."
    db[[topic]] <- doc
}
destination <- "crates/r-base/src/assets/packages/base/Rd.rds"
# Each record can be decoded independently, including its source environment.
# Compress the archive once so repeated syntax is shared across topics.
records <- lapply(db, serialize, connection = NULL)
saveRDS(records, destination, compress = "xz")
