simpleError <- function(msg, call = NULL)
    structure(class = c("simpleError", "error", "condition"),
              list(message = msg, call = call))
simpleWarning <- function(msg, call = NULL)
    structure(class = c("simpleWarning", "warning", "condition"),
              list(message = msg, call = call))
