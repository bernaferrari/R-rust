intToBits <- function(x) .Internal(intToBits(x))
rawToBits <- function(x) .Internal(rawToBits(x))
numToBits <- function(x) .Internal(numToBits(x))
numToInts <- function(x) .Internal(numToInts(x))

packBits <- function(x, type = c("raw", "integer", "double")) {
    type <- match.arg(type)
    .Internal(packBits(x, type))
}

rawShift <- function(x, n) .Internal(rawShift(x, n))

## GNU verbatim from src/library/base/R/raw.R.
charToRaw <- function(x) .Internal(charToRaw(x))
rawToChar <- function(x, multiple=FALSE) .Internal(rawToChar(x, multiple))
