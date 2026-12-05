## GNU's S3extensions.R nameOfClass arrangement exactly — the generic
## inherits() consults for classed non-character `what` arguments.
nameOfClass <- function(x) UseMethod("nameOfClass")

nameOfClass.default <- function(x) NULL
