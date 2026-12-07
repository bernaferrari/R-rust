simpleMessage <- function(msg, call = NULL)
    structure(class = c("simpleMessage", "message", "condition"),
              list(message = msg, call = call))


suppressMessages <-
function(expr, classes = "message")
    withCallingHandlers(expr,
                        message = function(c)
                            if (inherits(c, classes))
                                tryInvokeRestart("muffleMessage"))

.makeMessage <- function(..., domain = NULL, appendLF = FALSE) {
    msg <- if(...length()) paste(unlist(lapply(list(...), as.character)), collapse = "") else ""
    if(appendLF) paste0(msg, "\n") else msg
}

messageCondition <- function(message, ..., class = NULL, call = NULL)
    structure(list(message = as.character(message), call = call, ...),
              class = c(class, "message", "condition"))

packageStartupMessage <- function(..., domain = NULL, appendLF = TRUE) {
    call <- sys.call()
    msg <- .makeMessage(..., domain=domain, appendLF = appendLF)
    class <- c("packageStartupMessage", "simpleMessage")
    message(messageCondition(msg, class = class, call = call))
}
