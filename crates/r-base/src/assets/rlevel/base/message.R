simpleMessage <- function(msg, call = NULL)
    structure(class = c("simpleMessage", "message", "condition"),
              list(message = msg, call = call))

messageCondition <- function(message, ..., class = NULL, call = NULL)
    structure(list(message = as.character(message), call = call, ...),
              class = c(class, "message", "condition"))

suppressMessages <-
function(expr, classes = "message")
    withCallingHandlers(expr,
                        message = function(c)
                            if (inherits(c, classes))
                                tryInvokeRestart("muffleMessage"))
