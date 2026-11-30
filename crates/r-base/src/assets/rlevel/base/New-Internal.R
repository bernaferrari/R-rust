## GNU's encodeString exactly — elements wrap in the quote character,
## embedded control characters escaping through the backslash lattice.
encodeString <- function(x, width = 0, quote = "", na.encode = TRUE,
                         justify = c("left", "right", "centre", "none")) {
    justify <- match.arg(justify)
    ## GNU's escape lattice exactly — control characters and backslashes
    ## encoding as their escaped arrangements exactly as the lattice
    ## arranges, the encoding riding every element whether quoted or not.
    encode_one <- function(v) {
        chars <- strsplit(v, "", fixed = TRUE)[[1]]
        out <- character(0)
        for (ch in chars) {
            code <- utf8ToInt(ch)
            out <- c(out, if (ch == "\\") "\\\\"
                          else if (ch == "\n") "\\n"
                          else if (ch == "\t") "\\t"
                          else if (ch == "\r") "\\r"
                          else if (ch == "\a") "\\a"
                          else if (ch == "\b") "\\b"
                          else if (ch == "\f") "\\f"
                          else if (ch == "\v") "\\v"
                          else if (!is.na(code) && code < 32) sprintf("\\%03o", code)
                          else ch)
        }
        paste0(out, collapse = "")
    }
    out <- character(length(x))
    for (i in seq_along(x)) {
        v <- x[i]
        if (is.na(v)) {
            ## GNU's NA lattice exactly — na.encode rendering the angle
            ## arrangement exactly as the method arranges.
            ## GNU's missing lattice exactly — na.encode FALSE propagating
            ## the missingness exactly as the arrangement arranges.
            out[i] <- if (na.encode) "<NA>" else NA_character_
        } else {
            body <- encode_one(v)
            out[i] <- if (nzchar(quote)) paste0(quote, body, quote) else body
        }
    }
    ## width is a minimum field width: NA selects the maximum encoded
    ## width, width = 0 never justifies.
    w <- width
    if (is.na(w)) {
        w <- 0L
        for (nc in nchar(out, type = "width")) if (!is.na(nc) && nc > w) w <- nc
    }
    if (justify != "none" && w > 0) {
        for (i in seq_along(out)) {
            if (is.na(out[i])) next
            pad <- w - nchar(out[i], type = "width")
            if (pad > 0) {
                out[i] <- switch(justify,
                    right = paste0(strrep(" ", pad), out[i]),
                    centre = {
                        lp <- pad %/% 2
                        paste0(strrep(" ", lp), out[i], strrep(" ", pad - lp))
                    },
                    paste0(out[i], strrep(" ", pad)))
            }
        }
    }
    out
}

## GNU verbatim from src/library/base/R/New-Internal.R — thin .Internal
## wrappers whose closures carry GNU's exact argument matching.
atan2 <- function(y, x) .Internal(atan2(y, x))

do.call <- function(what, args, quote = FALSE, envir = parent.frame())
{
    if (!is.list(args))
	stop("second argument must be a list")
    if (quote)
	args <- lapply(args, enquote)
    .Internal(do.call(what, args, envir))
}

format.info <- function(x, digits = NULL, nsmall = 0L)
    .Internal(format.info(x, digits, nsmall))

gc <- function(verbose = getOption("verbose"),	reset=FALSE, full=TRUE)
{
    res <- .Internal(gc(verbose, reset, full))
    res <- matrix(res, 2L, 7L,
		  dimnames = list(c("Ncells","Vcells"),
		  c("used", "(Mb)", "gc trigger", "(Mb)",
		    "limit (Mb)", "max used", "(Mb)")))
    if(all(is.na(res[, 5L]))) res[, -5L] else res
}


lengths <- function(x, use.names=TRUE) .Internal(lengths(x, use.names))

assign <-
    function (x, value, pos = -1, envir = as.environment(pos),
              inherits = FALSE, immediate = TRUE)
    .Internal(assign(x, value, envir, inherits))

## do_list2env in ../../../main/envir.c
list2env <- function(x, envir = NULL, parent = parent.frame(),
		     hash = (length(x) > 100), size = max(29L, length(x)))
{
    if (is.null(envir)) envir <- new.env(hash=hash, parent=parent, size=size)
    .Internal(list2env(x, envir))
}

## GNU verbatim from src/library/base/R/unlist.R — the closure owns the
## recursive-control validation and the factor-collapsing lattice.
unlist <- function(x, recursive=TRUE, use.names=TRUE)
{
    ## for better error messages (islistfactor is not viisble)
    if(is.function(recursive) || length(recursive) != 1L)
        stop("'recursive' must be a length-1 vector")
    if(is.na(recursive)) stop("'recursive' is NA")
    if(.Internal(islistfactor(x, recursive))) {
        URapply <-
            if(recursive) # use rapply()
                 function(x, Fn) .Internal(unlist(rapply(x, Fn, how="list"), recursive, FALSE))
            else function(x, Fn) .Internal(unlist(lapply(x, Fn),             recursive, FALSE))
        lv <- unique(URapply(x, levels))
        nm <- if(use.names) names(.Internal(unlist(x, recursive, use.names)))
        res <- match(URapply(x, as.character), lv)
        ## we cannot make this ordered as level set may have been changed
        structure(res, levels=lv, names=nm, class="factor")
    } else .Internal(unlist(x, recursive, use.names))
}

## GNU verbatim from src/library/base/R/New-Internal.R.
nchar <- function(x, type = "chars", allowNA = FALSE, keepNA = NA)
    .Internal(nchar(x, type, allowNA, keepNA))

## GNU verbatim from src/library/base/R/New-Internal.R.
sprintf <- function(fmt, ...) .Internal(sprintf(fmt, ...))

## GNU verbatim from src/library/base/R/paste.R.
paste <- function (..., sep = " ", collapse = NULL, recycle0=FALSE)
    .Internal(paste(list(...), sep, collapse, recycle0))
paste0 <- function(..., collapse = NULL, recycle0=FALSE)
    .Internal(paste0(list(...), collapse, recycle0))
