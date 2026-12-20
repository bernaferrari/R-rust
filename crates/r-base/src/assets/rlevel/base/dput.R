## GNU verbatim lattice from src/library/base/R/New-Internal.R — the
## deparse control bitmap exactly as the integer codes in Defn.h pin it.

## convert deparsing options to bitmapped integer
..deparseOpts <-
    ## the exact order of these is determined by the integer codes in
    ## ../../../include/Defn.h
    c("all",
      "keepInteger", "quoteExpressions", "showAttributes", # 2,3,4
      "useSource", "warnIncomplete", "delayPromises",      # 5,6,7
      "keepNA", "S_compatible", "hexNumeric",              # 8,9,10
      "digits17", "niceNames"                              # 11,12
    , "exact"                                              # 13
      )

.deparseOpts <- function(control) {
    if(!length(control)) return(0) # fast exit
    opts <- pmatch(as.character(control), ..deparseOpts)
    if (anyNA(opts))
        stop(sprintf(ngettext(as.integer(sum(is.na(opts))),
                              "deparse option %s is not recognized",
                              "deparse options %s are not recognized"),
                     paste(sQuote(control[is.na(opts)]), collapse=", ")),
             call. = FALSE, domain = NA)
    if(any(opts == 1L)) { # "all" now == former ("all", "digits17") -- remain compatible
        if(any(opts == 13L))
            stop('"all" and "exact" are mutually exclusive')
        ## ensuring  c("all", "hexNumeric") does not give error below:
        opts <- unique(c(opts[opts != 1L], 2:6, 8L, if(!any(opts == 10L)) 11L,
                         12L)) # not {7,9} + 10 *or* 11
    } else if(any(opts == 13L)) { ## "exact" := ("all", "hexNumeric")
        opts <- unique(c(opts[opts != 13L], 2:6, 8L, 10L, 12L))
    }
    if(10L %in% opts && 11L %in% opts)
        stop('"hexNumeric" and "digits17" are mutually exclusive')
    sum(2^(opts-2))
}

deparse <-
    function(expr, width.cutoff = 60L,
	     backtick = mode(expr) %in% c("call", "expression", "(", "function"),
	     control = c("keepNA", "keepInteger", "niceNames", "showAttributes"),
             nlines = -1L)
{
    ## With the defaults the internal renderer already supplies the same
    ## control bits and line limit. No option matching or quote fixup is needed.
    if (missing(control) && missing(nlines))
        return(.Internal(deparse(expr, width.cutoff, backtick)))
    opts <- .deparseOpts(control)
    out <- .Internal(deparse(expr, width.cutoff, backtick, opts, nlines))
    ## GNU deparse.c never wraps top-level pairlists or `~` formulas in
    ## quote(), even when quoteExpressions (bit 2) is enabled.
    if (bitwAnd(as.integer(opts), 2L) != 0L && length(out) >= 1L &&
        startsWith(out[1L], "quote(") &&
        (is.pairlist(expr) ||
         (is.call(expr) && identical(expr[[1L]], as.name("~"))))) {
        out[1L] <- substr(out[1L], 7L, nchar(out[1L]))
        last <- length(out)
        if (endsWith(out[last], ")"))
            out[last] <- substr(out[last], 1L, nchar(out[last]) - 1L)
    }
    out
}

## GNU verbatim from src/library/base/R/dput.R — the public closure whose
## character-file unwrapping opens and closes its own connection exactly
## as the file() lattice arranges.
dput <-
    function(x, file = "", ## keep in sync with deparse()  ./New-Internal.R :
	     control = c("keepNA", "keepInteger", "niceNames", "showAttributes"))
{
    if(is.character(file))
        if(nzchar(file)) {
            file <- file(file, "wt")
            on.exit(close(file))
        } else file <- stdout()
    .Internal(dput(x, file, .deparseOpts(control)))
}
