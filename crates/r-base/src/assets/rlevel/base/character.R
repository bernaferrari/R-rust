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
