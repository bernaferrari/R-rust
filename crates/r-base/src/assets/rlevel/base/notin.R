# GNU's %notin% exactly as base arranges — the negated membership infix
# reading through match exactly as the R-level definition composes.
`%notin%` <- function(x, table) match(x, table, nomatch = 0L) == 0L
