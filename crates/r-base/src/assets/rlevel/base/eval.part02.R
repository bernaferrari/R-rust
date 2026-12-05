eval.parent <- function(expr, n = 1) eval(expr, parent.frame(n + 1))

evalq <-
    function (expr, envir = parent.frame(), enclos = if (is.list(envir) ||
    is.pairlist(envir)) parent.frame() else baseenv())
      eval(substitute(expr), envir, enclos)

