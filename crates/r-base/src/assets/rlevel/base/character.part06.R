## GNU base/R/character.R. Dispatch as.character before the internal
## syntactic repair. Give unchanged spellings priority over repaired ones.
make.names <- function(names, unique = FALSE, allow_ = TRUE)
{
    names <- as.character(names)
    names2 <- .Internal(make.names(names, allow_))
    if (unique) {
        o <- order(names != names2)
        names2[o] <- make.unique(names2[o])
    }
    names2
}

make.unique <- function(names, sep = ".") .Internal(make.unique(names, sep))
