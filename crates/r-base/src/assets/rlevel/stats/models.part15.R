# GNU's formula.terms exactly — the terms object stripping to its
# formula core with the environment retained exactly as models.R arranges.
formula.terms <- function(x, ...) {
    env <- attr(x, ".Environment")
    attributes(x) <- list(class = "formula")
    attr(x, ".Environment") <- if (!is.null(env)) env else globalenv()
    x
}

