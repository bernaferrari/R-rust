# R-level base definitions, evaluated into the base environment at bootstrap

# GNU's trivial base closures exactly as base/R sources define them —
# force is the identity that evaluates its argument, the quote family
# pastes the ASCII forms the C locale arranges, noquote is the class
# wrapper, and eval.parent/evalq ride the eval envir machinery.
force <- function(x) x

