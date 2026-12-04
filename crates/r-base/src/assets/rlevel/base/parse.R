## str2lang exactly as GNU's single-expression parse arrangement.
str2lang <- function(s) parse(text = s, keep.source = FALSE)[[1L]]

## GNU's R-level str2expression arrangement exactly — the expression-vector
## parse companion to str2lang.
str2expression <- function(text) parse(text = text, keep.source = FALSE)

