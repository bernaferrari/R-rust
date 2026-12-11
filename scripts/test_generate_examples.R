# Run from the repository root with the pinned GNU Rscript --vanilla.
source("scripts/generate_examples.R")
test_generation <- function() {
    out <- tempfile("examples-")
    dir.create(out)
    on.exit(unlink(out, recursive = TRUE))
    names <- c("examples.data", "examples.index")
    dest <- file.path(out, names)
    hashes <- function(paths) unname(tools::md5sum(paths))

    generate_examples("stats4", out)
    original <- hashes(dest)
    stopifnot(identical(original, hashes(file.path(
        "crates/r-base/src/assets/packages/stats4", names))))

    expect_failure <- function(expr, message) {
        failure <- tryCatch({ force(expr); NULL }, error = conditionMessage)
        stopifnot(identical(failure, message),
                  identical(hashes(dest), original),
                  !dir.exists(file.path(out, ".examples-stage")))
    }
    expect_failure(generate_examples("utils", out, limit = 10L),
                   "Example archive exceeds 10 bytes")

    # Fail the second rename only, so the previous payload must be restored.
    publish <- generate_examples
    environment(publish) <- list2env(list(file.rename = function(from, to) {
        if (to == dest[2L]) return(FALSE)
        base::file.rename(from, to)
    }), parent = environment(generate_examples))
    expect_failure(publish("utils", out), "Cannot publish example index")
    generate_examples("utils", out)
    stopifnot(identical(hashes(dest), hashes(file.path(
        "crates/r-base/src/assets/packages/utils", names))))
}
test_generation()
