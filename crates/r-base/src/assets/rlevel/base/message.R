simpleMessage <- function(msg, call = NULL)
    structure(class = c("simpleMessage", "message", "condition"),
              list(message = msg, call = call))

