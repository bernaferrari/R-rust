## str2lang exactly as GNU's single-expression parse arrangement.
str2lang <- function(s) parse(text = s, keep.source = FALSE)[[1L]]

