# GNU's symbol coercion exactly as the primitive's string-to-name conversion.
as.symbol <- as.name

as.vector <- function(x, mode = "any") .Internal(as.vector(x, mode))
