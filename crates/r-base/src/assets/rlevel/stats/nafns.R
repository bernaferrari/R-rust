# GNU's na.fail/na.omit lattice exactly as the missingness arrangements arrange.
na.fail <- function(object, ...) UseMethod("na.fail")
na.fail.default <- function(object, ...) {
    if (any(is.na(object)))
        stop("missing values in object")
    object
}
na.fail.data.frame <- function(object, ...) {
    if (any(is.na(object)))
        stop("missing values in object")
    object
}
na.omit <- function(object, ...) UseMethod("na.omit")

## GNU's na.omit.default exactly as stats/R/nafns.R arranges — atomic
## vectors and matrices only, the omitted positions carrying the removed
## entry names with class "omit" in the na.action attribute.
na.omit.default <- function(object, ...)
{
    ## only handle vectors and matrices
    if (!is.atomic(object)) return(object)
    d <- dim(object)
    if (length(d) > 2L) return(object)
    omit <- seq_along(object)[is.na(object)]
    if (length(omit) == 0L) return(object)
    if (length(d)){
        omit <- unique(((omit-1) %% d[1L]) + 1L)
        nm <- rownames(object)
        object <- object[-omit, , drop=FALSE]
    } else {
        nm <- names(object)
        object <- object[-omit]
    }
    if (any(omit > 0L)) {
	names(omit) <- nm[omit]
	attr(omit, "class") <- "omit"
	attr(object, "na.action") <- omit
    }
    object
}

## GNU's na.omit.data.frame exactly as stats/R/nafns.R arranges — row
## missingness pooling every column's is.na lattice, matrix columns
## contributing every margin, the na.action attribute carrying the row
## names exactly as setNames arranges.
na.omit.data.frame <- function(object, ...)
{
    if (.Internal(rportNumericFrame(object, TRUE))) return(object)
    ## Assuming a data.frame like object
    n <- length(object)
    omit <- logical(nrow(object))
    vars <- seq_len(n)
    update <- FALSE
    for(j in vars) {
	x <- object[[j]]
	update <- update || !is.null(attributes(x))
	if(!is.atomic(x)) {
	    update <- TRUE
	    next
	}
	## variables are assumed to be either some sort of matrix, numeric,...
	x <- is.na(x)
	d <- dim(x)
	if(is.null(d) || length(d) != 2L)
	    omit <- omit | x
	else # matrix
	    for(ii in 1L:d[2L])
		omit <- omit | x[, ii]
    }
    if (any(omit > 0L)) {
	xx <- object[!omit, , drop = FALSE]
	temp <- setNames(seq(omit)[omit],
			 attr(object, "row.names")[omit])
	attr(temp, "class") <- "omit"
	attr(xx, "na.action") <- temp
	object <- xx
    } else if (update) ## for now preserve previous behavior
	object <- object[!omit, , drop = FALSE]
    object
}

## GNU's na.exclude lattice exactly as stats/R/nafns.R arranges — the
## same omission shapes stamped class "exclude" so naresid reconstructs
## rather than drops.
na.exclude <- function(object, ...) UseMethod("na.exclude")

na.exclude.default <- function(object, ...)
{
    ## only handle vectors and matrices
    if (!is.atomic(object)) return(object)
    d <- dim(object)
    if (length(d) > 2L) return(object)
    omit <- seq_along(object)[is.na(object)]
    if (length(omit) == 0L) return(object)
    if (length(d)){
        omit <- unique(((omit-1) %% d[1L]) + 1L)
        nm <- rownames(object)
        object <- object[-omit, , drop=FALSE]
    } else {
        nm <- names(object)
        object <- object[-omit]
    }
    if (any(omit > 0L)) {
	names(omit) <- nm[omit]
	attr(omit, "class") <- "exclude"
	attr(object, "na.action") <- omit
    }
    object
}

na.exclude.data.frame <- function(object, ...)
{
    if (.Internal(rportNumericFrame(object, TRUE))) return(object)
    ## Assuming a data.frame like object
    n <- length(object)
    omit <- logical(nrow(object))
    vars <- seq_len(n)
    update <- FALSE
    for(j in vars) {
	x <- object[[j]]
	update <- update || !is.null(attributes(x))
	if(!is.atomic(x)) {
	    update <- TRUE
	    next
	}
	x <- is.na(x)
	d <- dim(x)
	if(is.null(d) || length(d) != 2L)
	    omit <- omit | x
	else # matrix
	    for(ii in 1L:d[2L])
		omit <- omit | x[, ii]
    }
    if (any(omit > 0L)) {
	xx <- object[!omit, , drop = FALSE]
	temp <- setNames(seq(omit)[omit],
			 attr(object, "row.names")[omit])
	attr(temp, "class") <- "exclude"
	attr(xx, "na.action") <- temp
	object <- xx
    } else if (update)
	object <- object[!omit, , drop = FALSE]
    object
}
