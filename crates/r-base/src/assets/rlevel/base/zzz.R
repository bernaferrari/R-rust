is.atomic <- function(x) typeof(x) %in% c("NULL", "logical", "integer", "double", "complex", "character", "raw")

is.recursive <- function(x) typeof(x) %in% c("list", "pairlist", "closure", "environment", "language", "expression", "symbol")

