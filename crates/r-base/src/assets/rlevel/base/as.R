as.single <- function(x,...) UseMethod("as.single")
as.single.default <- function(x,...)
    structure(.Internal(as.vector(x,"double")), Csingle=TRUE)

as.symbol <- function(x) .Internal(as.vector(x, "symbol"))
as.name <- as.symbol

as.vector <- function(x, mode = "any") .Internal(as.vector(x, mode))

as.vector.data.frame <- function(x, mode = "any") {
    x <- as.list.data.frame(x)
    if(mode %in% c("any", "list"))
        x
    else as.vector(x, mode=mode)
}

## GNU as.null generic/default exactly as base/R/as.R arranges.
as.null <- function(x,...) UseMethod("as.null")
as.null.default <- function(x,...) NULL

## GNU as.expression generic/default exactly as base/R/as.R arranges.
as.expression <- function(x,...) UseMethod("as.expression")
as.expression.default <- function(x,...) .Internal(as.vector(x, "expression"))
