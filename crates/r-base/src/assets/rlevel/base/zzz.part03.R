# GNU's exact type predicates verbatim from base sources — language
# objects are the call/symbol pair, data.class the class-or-shape-or-mode
# resolution.
is.language <- function(x) typeof(x) %in% c("language", "symbol")

