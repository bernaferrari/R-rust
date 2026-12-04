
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
str <- function(object, ...) {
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
                paste(format(vals, trim = TRUE), collapse = " ")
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
            cat(prefix, "'data.frame': ", nrow(x), " obs. of ", length(x), " variables\n", sep = "")
            nms <- names(x)
            for (i in seq_along(x)) {
                str.describe(x[[i]], paste0(prefix, " $ ", nms[i], ":"))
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
            cat(prefix, " ", typeof(x), " ", paste(d, collapse = " "), "\n", sep = "")
        } else if (typeof(x) == "expression") {
            # Expressions answer the whole construction deparsed under
            # two spaces exactly as GNU's golden pins.
            cat(prefix, "  ", paste(deparse(x), collapse = " "), "\n", sep = "")
        } else {
            cat(prefix, " ", str.atomic(x), "\n", sep = "")
            str.attributes(x, prefix)
        }
    }
    str.describe(object, "")
    invisible()
}
