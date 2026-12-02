simpleError <- function(msg, call = NULL)
    structure(class = c("simpleError", "error", "condition"),
              list(message = msg, call = call))
simpleWarning <- function(msg, call = NULL)
    structure(class = c("simpleWarning", "warning", "condition"),
              list(message = msg, call = call))

suppressWarnings <- function(expr, classes = "warning") {
    withCallingHandlers(expr,
                        warning = function(w)
                            if (inherits(w, classes))
                                tryInvokeRestart("muffleWarning"))
}

.handleSimpleError <- function(h, msg, call)
    h(simpleError(msg, call))
