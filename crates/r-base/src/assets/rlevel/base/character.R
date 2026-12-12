as.character.default <- function(x,...) .Internal(as.vector(x, "character"))
as.character.factor <- function(x,...) .Internal(asCharacterFactor(x))

## GNU verbatim from src/library/base/R/character.R — the substring
## closures own coercion, NULL-stop dropping, and recycling shape.
substr <- function(x, start, stop)
{
    if(!is.character(x)) x <- as.character(x)
    .Internal(substr(x, as.integer(start), if(!is.null(stop)) as.integer(stop)))
}

substring <- function(text, first, last=NULL)
{
    if(!is.character(text)) text <- as.character(text)
    n <- max(lt <- length(text), length(first), length(last))
    if(lt && lt < n) text <- rep_len(text, length.out = n)
    .Internal(substr(text, as.integer(first), if(!is.null(last)) as.integer(last)))
}

`substr<-` <- function(x, start, stop, value)
    .Internal(`substr<-`(x, as.integer(start), if(!is.null(stop)) as.integer(stop), value))

`substring<-` <- function(text, first, last=NULL, value)
    .Internal(`substr<-`(text, as.integer(first), if(!is.null(last)) as.integer(last), value))

## GNU verbatim from src/library/base/R/character.R.
startsWith <- function(x, prefix) .Internal(startsWith(x, prefix))
endsWith <- function(x, suffix) .Internal(endsWith(x, suffix))

toupper <- function(x)
{
    if(!is.character(x)) x <- as.character(x)
    .Internal(toupper(x))
}

tolower <- function(x)
{
    if(!is.character(x)) x <- as.character(x)
    .Internal(tolower(x))
}

chartr <- function(old, new, x)
{
    if(!is.character(x)) x <- as.character(x)
    .Internal(chartr(old, new, x))
}

## GNU R src/library/base/R/character.R
abbreviate <-
    function(names.arg, minlength = 4L, use.classes = TRUE, dot = FALSE,
             strict = FALSE, method = c("left.kept", "both.sides"),
             named = TRUE)
{
    if(minlength <= 0L) {
        x <- rep.int("", length(names.arg))
        if(named) names(x) <- names.arg
        return(x)
    }
    ## need to remove leading/trailing spaces before we check for dups
    names.arg <- sub("^ +", "", sub(" +$", "", as.character(names.arg)))
    dups <- duplicated(names.arg)
    old <- names.arg
    if(any(dups)) names.arg <- names.arg[!dups]
    x <- names.arg
    if(strict) {
        x[] <- .Internal(abbreviate(x, minlength, use.classes))
    } else {
        method <- match.arg(method)
        if(method == "both.sides")
            ## string reversion: FIXME reverse .Internal(abbreviate(.))
            chRev <- function(x)
                vapply(lapply(strsplit(x, NULL), rev),
                       paste, "", collapse = "")
        dup2 <- rep.int(TRUE, length(names.arg))
        these <- names.arg
        repeat {
            ans <- .Internal(abbreviate(these, minlength, use.classes))
            ## NB: fulfills   max(nchar(ans)) <= minlength
            x[dup2] <- ans
            if(!any(dup2 <- duplicated(x))) break
            if(method == "both.sides") { ## abbreviate the dupl. ones from the other side:
                x[dup2] <- chRev(.Internal(abbreviate(chRev(names.arg[dup2]),
                                                      minlength, use.classes)))
                if(!any(dup2 <- duplicated(x))) break
            }
            minlength <- minlength+1
            dup2 <- dup2 | match(x, x[dup2], 0L)
            these <- names.arg[dup2]
        }
    }
    if(any(dups))
        x <- x[match(old, names.arg)]
    if(dot) {                       # add "." where we did abbreviate:
        chgd <- x != old
        x[chgd] <- paste0(x[chgd],".")
    }
    if(named) names(x) <- old
    x
}
