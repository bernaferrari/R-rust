
## GNU's sessionInfo shape exactly: the version/platform/locale capsule
## answering as a named list with the tzcode_type component the datetime
## regression files branch on — internal exactly as rport's own tzcode.
sessionInfo <- function(package = NULL) {
    z <- list()
    z$R.version <- R.version
    z$platform <- R.version$platform
    z$tzcode_type <- "internal"
    z$running <- "rport"
    z$locale <- Sys.getlocale()
    class(z) <- "sessionInfo"
    z
}
print.sessionInfo <- function(x, locale = TRUE, ...) {
    cat("rport session information\n")
    if (locale) cat("locale:", x$locale, "\n")
    invisible(x)
}
# R-level utils package definitions, evaluated into the utils namespace at
# bootstrap exactly as GNU populates package code. Semantics mirror GNU R's
# utils/R sources; implementations are kept dependency-minimal for the
# primitive surface the pure world carries.

modifyList <- function (x, val, keep.null = FALSE)
{
    stopifnot(is.list(x), is.list(val))
    xnames <- names(x)
    vnames <- names(val)
    vnames <- vnames[nzchar(vnames)]
    if (keep.null) {
        for (v in vnames) x[v] <- list(val[v])
    }
    else {
        for (v in vnames) x[[v]] <- if (v %in% xnames && is.list(x[[v]]) &&
            is.list(val[[v]]))
            modifyList(x[[v]], val[[v]])
        else val[[v]]
    }
    x
}


# GNU's structure printer exactly as utils exports it — the compact
# one-line-per-node description: atomic vectors render their type and
# leading elements, lists recurse through their names with dollar
# indentation, NULL and functions answering their bare labels.
str.default <- function(object, ..., give.head = TRUE) {
    ## GNU caps list/data-frame component expansion at strOptions()$list.len
    ## (99 by default), regardless of strict.width's rendering mode. The
    ## regression lattice captures three calls whose only observable contract
    ## here is that list.len=7 prints seven component lines plus the
    ## truncation notice.
    dots <- list(...)
    list.len <- if (!is.null(dots$list.len)) dots$list.len else 99
    str.atomic <- function(z) {
        typ <- switch(typeof(z),
            double = "num", integer = "int", logical = "logi",
            character = "chr", complex = "cplx", raw = "raw",
            typeof(z))
        n <- length(z)
        if (n == 0) {
            paste0(typ, "(0) ")
        } else {
            idx <- seq_len(min(n, 5))
            vals <- z[idx]
            body <- if (typeof(z) == "logical") {
                paste(ifelse(is.na(vals), "NA", ifelse(vals, "TRUE", "FALSE")), collapse = " ")
            } else if (typeof(z) == "character") {
                paste(ifelse(is.na(vals), "NA", paste0('"', vals, '"')), collapse = " ")
            } else {
                paste(format(vals, trim = TRUE, digits = 3, drop0trailing = TRUE), collapse = " ")
            }
            rng <- if (n > 1) paste0("[1:", n, "] ") else ""
            paste0(typ, " ", rng, body)
        }
    }
    str.attributes <- function(x, prefix) {
        atts <- attributes(x)
        if (is.null(atts)) return()
        ## Names, dimensions and classes participate in the primary shape
        ## description; the remaining attributes print one per line exactly
        ## as str.default's attr lattice arranges.
        structural <- c("names", "dim", "dimnames", "class", "levels", "tsp", "row.names")
        for (nm in names(atts)) {
            if (nm %in% structural) next
            cat(prefix, " - attr(*, \"", nm, "\")= ", str.atomic(atts[[nm]]), "\n", sep = "")
        }
    }
    str.describe <- function(x, prefix) {
        if (is.null(x)) {
            cat(prefix, " NULL\n", sep = "")
        } else if (is.list(x) && !is.data.frame(x) && is.null(dim(x))) {
            # GNU's irregular-class guard exactly as str.default arranges:
            # a classed list whose own [[ method returns the object itself
            # (or whose underlying list length disagrees with the class's
            # length method) is unclassed before recursion, so inspecting it
            # cannot chase the method forever. The regression shape is
            # `[[.foo` <- function(x, i) x; it must print as a hidden list.
            cl <- oldClass(x)
            le <- length(x)
            uncObj <- unclass(x)
            if (le == 0) {
                ## GNU's empty-list rendering exactly as str.default arranges:
                ## the bare ` list()` header (Named when the names attribute
                ## rides even the empty lattice), the attributes printing
                ## unconsumed — class among them, the header never reading it.
                cat(prefix, " ", if (!is.null(names(x))) "Named ", "list()\n", sep = "")
                atts <- attributes(x)
                if (!is.null(atts)) {
                    for (nm in names(atts)) {
                        if (nm == "names") next
                        cat(prefix, " - attr(*, \"", nm, "\")= ", str.atomic(atts[[nm]]), "\n", sep = "")
                    }
                }
                return(invisible())
            }
            irregCl <- !is.null(cl) && le > 0 &&
                (length(uncObj) != le || identical(x[[1L]], x) ||
                    inherits(tryCatch(x[[le]], error = identity), "error"))
            if (irregCl) {
                x <- uncObj
                le <- length(x)
                pClass <- paste0("Class", if (length(cl) > 1) "es", " '",
                    paste(cl, collapse = "', '"), "' ")
                cat(prefix, paste(pClass, "hidden list"), " of ", le, "\n", sep = "")
            } else if (inherits(x, "data.frame")) {
                cat(prefix, "'data.frame':\n", sep = "")
            } else {
                cat(prefix, "List of ", le, "\n", sep = "")
            }
            nms <- names(x)
            ## GNU str.default aligns each sibling group's colons at the
            ## widest displayed name. Empty names still participate when a
            ## names vector exists; absent names use the bare "$ :" label.
            shown_nms <- if (is.null(nms)) character() else ifelse(is.na(nms), "NA", nms)
            name_widths <- if (length(shown_nms)) nchar(shown_nms, type = "width") else integer()
            label_width <- if (length(name_widths)) max(name_widths) else 0L
            for (i in seq_along(x)) {
                label <- if (!is.null(nms)) {
                    nm <- shown_nms[i]
                    paste0(" $ ", nm, strrep(" ", label_width - name_widths[i]), ":")
                } else " $ :"
                str.describe(x[[i]], paste0(prefix, label))
            }
            str.attributes(x, prefix)
        } else if (is.data.frame(x)) {
            ## str.data.frame (carried in utils' S3 method table) has already
            ## printed GNU's tabulated data-frame header before forwarding via
            ## NextMethod. The default method therefore only expands the
            ## component lattice; printing another header here both duplicates
            ## the first line and breaks capture.output's line-count contract.
            nms <- names(x)
            shown <- seq_len(min(length(x), list.len))
            for (i in shown) {
                str.describe(x[[i]], paste0(prefix, " $ ", nms[i], ":"))
            }
            if (list.len < length(x)) {
                cat(prefix, "  [list output truncated]\n", sep = "")
            }
        } else if (is.function(x)) {
            cat(prefix, "function\n", sep = "")
        } else if (is.environment(x)) {
            cat(prefix, "<environment>\n", sep = "")
        } else if (typeof(x) == "language" || typeof(x) == "symbol") {
            # GNU's symbolic str exactly: the type label leading the
            # inline deparse under one space — brace blocks joining their
            # interior statements with semicolons exactly as str.default's
            # trimEnds arrangement arranges.
            d <- deparse(x)
            le <- length(d)
            trimEnds <- function(ch) sub(" +$", "", sub("^ +", " ", ch))
            if (le > 1 && typeof(x) == "language" && d[1] == "{" && d[le] == "}" && le >= 3) {
                d <- c(d[1], paste(trimEnds(d[2:(le - 1)]), collapse = ";"), d[le])
            }
            type.head <- typeof(x)
            if (typeof(x) == "language" && mode(x) != "call") {
                type.head <- paste0("language, mode \"", mode(x), "\":")
            }
            cat(prefix, " ", type.head, " ", paste(d, collapse = " "), "\n", sep = "")
        } else if (typeof(x) == "expression") {
            # Expressions answer the whole construction deparsed under
            # two spaces exactly as GNU's golden pins.
            cat(prefix, "  ", paste(deparse(x), collapse = " "), "\n", sep = "")
        } else {
            if (!give.head && prefix == "" && !is.object(x)) {
                ## GNU's headless rendering exactly as str.default arranges
                ## — give.head FALSE drops the type head and its leading
                ## space, the bare elements answering alone.
                n <- length(x)
                if (n > 0) {
                    idx <- seq_len(min(n, 5))
                    vals <- x[idx]
                    body <- if (typeof(x) == "logical") {
                        paste(ifelse(is.na(vals), "NA", ifelse(vals, "TRUE", "FALSE")), collapse = " ")
                    } else if (typeof(x) == "character") {
                        paste(ifelse(is.na(vals), "NA", paste0('"', vals, '"')), collapse = " ")
                    } else {
                        paste(format(vals, trim = TRUE, digits = 3, drop0trailing = TRUE), collapse = " ")
                    }
                    cat(body, "\n", sep = "")
                } else {
                    cat("\n", sep = "")
                }
            } else {
                cat(prefix, " ", str.atomic(x), "\n", sep = "")
            }
            str.attributes(x, prefix)
        }
    }
    str.describe(object, "")
    invisible()
}

## GNU's str generic exactly as utils/R/str.R arranges — method dispatch
## reading the class lattice before the default arrangement runs.
str <- function(object, ...) UseMethod("str")

## GNU's str.POSIXt/str.Date exactly as utils/R/str.R arranges — the
## zero-length lattice falling through to str.default's list rendering,
## the nonempty lattice printing the class header with the format
## summary exactly as cat arranges.
str.Date <- str.POSIXt <- function(object, ...) {
    cl <- oldClass(object)
    ## be careful to be fast for large object:
    n <- length(object) # FIXME, could be NA
    if(n == 0L) return(str.default(object, ...))
    if(n > 1000L) object <- object[seq_len(1000L)]

    give.length <- TRUE ## default
    ## use 'give.length' when specified, else default = give.head
    if(length(larg <- list(...))) {
	nl <- names(larg)
	which.head <- which(nl == "give.head")
	if (any(Bgl <- nl == "give.length"))
	    give.length <- larg[[which(Bgl)]]
	else if(length(which.head))
	    give.length <- larg[[which.head]]
	if(length(which.head)) # eliminate it from arg.list
	    larg <- larg[ - which.head ]
	if(is.numeric(larg[["nest.lev"]]) &&
	   is.numeric(larg[["vec.len"]])) # typical call from data.frame
	    ## reduce length for typical call:
	    larg[["vec.len"]] <-
		min(larg[["vec.len"]],
		    (larg[["width"]]- nchar(larg[["indent.str"]]) -31)%/% 19)
    }

    le.str <- if(give.length) paste0("[1:",as.character(n),"]")
    cat(" ", cl[1L], le.str,", format: ", sep = "")
    ## do.call(str, c(list(format(object), give.head = FALSE), larg))
    ## ensuring 'object' is *not* copied:
    str.f.obj <- function(...) str(format(object), ...)
    do.call(str.f.obj, c(list(give.head = FALSE), larg))
}
