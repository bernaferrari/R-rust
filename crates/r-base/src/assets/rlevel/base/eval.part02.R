eval.parent <- function(expr, n = 1) eval(expr, parent.frame(n + 1))

evalq <- function(expr, envir = parent.frame(), enclos = NULL) eval(expr, envir)

