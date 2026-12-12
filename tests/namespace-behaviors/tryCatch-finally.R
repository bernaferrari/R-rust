events <- character()
x <- base::tryCatch(stop("deliberate"), error = function(e) {
    events <<- c(events, conditionMessage(e))
    7L
}, finally = events <- c(events, "finally"))
dput(list(result = x, events = events))
