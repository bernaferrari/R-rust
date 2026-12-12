f <- function(x) missing(x)
f()

# Lexical calls for directly bound missing arguments and promises
x <- quote(expr=)
handler <- function(e) {print(conditionMessage(e)); print(conditionCall(e))}
tryCatch(identical(x, 1),error=handler)
tryCatch(print(deparse(x)),error=handler)
f <- function(y) identical(y,1)
tryCatch(f(),error=handler)
g <- function() print(x)
tryCatch(g(),error=handler)
tryCatch(f(x),error=handler)
tryCatch(stop("after missing"),error=handler)
