## use.names is new in 3.1.0: avoid partial/positional matching


## GNU's isFALSE exactly — the strict length-one non-NA false test.
isFALSE <- function(x) is.logical(x) && length(x) == 1L && !is.na(x) && !x


