## use.names is new in 3.1.0: avoid partial/positional matching

identical <- function(x, y, num.eq = TRUE, single.NA = TRUE,
                      attrib.as.set = TRUE, ignore.bytecode = TRUE,
                      ignore.environment = FALSE, ignore.srcref = TRUE,
                      extptr.as.ref = FALSE)
    .Internal(identical(x, y, num.eq, single.NA, attrib.as.set,
                        ignore.bytecode, ignore.environment, ignore.srcref,
                        extptr.as.ref))

## GNU's isFALSE exactly — the strict length-one non-NA false test.
isFALSE <- function(x) is.logical(x) && length(x) == 1L && !is.na(x) && !x


