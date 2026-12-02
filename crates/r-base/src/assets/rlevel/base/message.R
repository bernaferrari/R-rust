simpleMessage <- function(msg, call = NULL)
    structure(class = c("simpleMessage", "message", "condition"),
              list(message = msg, call = call))


suppressMessages <-
function(expr, classes = "message")
    withCallingHandlers(expr,
                        message = function(c)
                            if (inherits(c, classes))
                                tryInvokeRestart("muffleMessage"))
