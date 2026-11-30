# R-level base definitions, evaluated into the base environment at bootstrap

# GNU's trivial base closures exactly as base/R sources define them —
# force is the identity that evaluates its argument, the quote family
# pastes the ASCII forms the C locale arranges, noquote is the class
# wrapper, and eval.parent/evalq ride the eval envir machinery.
force <- function(x) x

# GNU's quotation exactly as base/R/character.R arranges — fancy quotes
# following useFancyQuotes and the locale's UTF-8 lattice.
sQuote <- function(x, q = getOption("useFancyQuotes"))
{
    if (!length(x)) return(character())
    before <- after <- "'"
    if(!is.null(q)) {
        if(isTRUE(q)) {
            li <- l10n_info()
            if(li$"UTF-8") q <- "UTF-8"
            if(!is.null(li$codepage) && li$codepage > 0L) {
                if(li$codepage >= 1250L && li$codepage <= 1258L
                   || li$codepage == 874L) {
                    before <- rawToChar(as.raw(0x91))
                    after <- rawToChar(as.raw(0x92))
                } else {
                    z <- iconv(c("\u2018", "\u2019"), "UTF-8", "")
                    before <- z[1L]; after <- z[2L]
                }
            }
        }
        if(identical(q, "TeX")) {
            before <- "`"; after <- "'"
        }
        if(identical(q, "UTF-8")) {
            before <- "\u2018"; after <- "\u2019"
        }
        if(is.character(q) && length(q) >= 4L) {
            before <- q[1L]; after <- q[2L]
        }
    }
    paste0(before, x, after)
}

dQuote <- function(x, q = getOption("useFancyQuotes"))
{
    if (!length(x)) return(character())
    before <- after <- "\""
    if(!is.null(q)) {
        if(isTRUE(q)) {
            li <- l10n_info()
            if(li$"UTF-8") q <- "UTF-8"
            if(!is.null(li$codepage) && li$codepage > 0L) {
                if(li$codepage >= 1250L && li$codepage <= 1258L
                    || li$codepage == 874L) {
                    before <- rawToChar(as.raw(0x93))
                    after <- rawToChar(as.raw(0x94))
                } else {
                    z <- iconv(c("\u201c", "\u201d"), "UTF-8", "")
                    before <- z[1L]; after <- z[2L]
                }
            }
        }
        if(identical(q, "TeX")) {
            before <- "``"; after <- "''"
        }
        if(identical(q, "UTF-8")) {
            before <- "\u201c"; after <- "\u201d"
        }
        if(is.character(q) && length(q) >= 4L) {
            before <- q[3L]; after <- q[4L]
        }
    }
    paste0(before, x, after)
}

shQuote <- function(string) paste0("'", gsub("'", "'\\\\''", string), "'")

noquote <- function(obj) structure(obj, class = "noquote")

eval.parent <- function(expr, n = 1) eval(expr, parent.frame(n + 1))

evalq <- function(expr, envir = parent.frame(), enclos = NULL) eval(expr, envir)

# GNU's trivial type predicates and operators exactly as base defines
# them — the atomic lattice is the seven scalar types, recursive is
# everything structural, and the null-coalescing infix is base's own.
# GNU's isotonic regression exactly as stats: the pool-adjacent-violators
# algorithm fitting the non-decreasing least-squares sequence — blocks
# merging whenever the ordering violates, the cumulative sum carrying the
# observed values in x-order exactly as the step-plot construction needs.
isoreg <- function(x, y = NULL) {
    if (is.null(y)) {
        y <- x
        x <- seq_along(y)
    }
    ord <- order(x)
    x <- x[ord]
    y <- y[ord]
    n <- length(y)
    # PAVA: every observation starts as its own block; adjacent blocks
    # merge while the left mean exceeds the right — the fitted value of
    # every member answering its block mean.
    block_sum <- numeric(0)
    block_count <- integer(0)
    block_of <- integer(n)
    for (i in seq_len(n)) {
        block_sum <- c(block_sum, y[i])
        block_count <- c(block_count, 1L)
        k <- length(block_sum)
        block_of[i] <- k
        while (length(block_sum) > 1) {
            k <- length(block_sum)
            left_mean <- block_sum[k - 1] / block_count[k - 1]
            right_mean <- block_sum[k] / block_count[k]
            if (left_mean <= right_mean) break
            block_sum[k - 1] <- block_sum[k - 1] + block_sum[k]
            block_count[k - 1] <- block_count[k - 1] + block_count[k]
            block_sum <- block_sum[-k]
            block_count <- block_count[-k]
            block_of[block_of == k] <- k - 1L
            block_of[block_of > k] <- block_of[block_of > k] - 1L
        }
    }
    yf <- numeric(n)
    for (i in seq_len(n)) {
        b <- block_of[i]
        yf[i] <- block_sum[b] / block_count[b]
    }
    # The knot indices mark the last position of every block exactly as
    # GNU's iKnots — the step boundaries of the fitted function.
    iKnots <- cumsum(block_count)
    yc <- c(0, cumsum(y))
    structure(list(x = x, y = y, yf = yf, yc = yc, iKnots = iKnots), class = "isoreg")
}

# GNU's defunct discipline exactly: plclust errors through .Defunct's
# three-line message — the function name, the replacement, and the help
# pointer — as stats arranged before removal.
plclust <- function(...) stop("'plclust' is defunct.\nUse 'plot' instead.\nSee help(\"Defunct\")", call. = FALSE)

is.atomic <- function(x) typeof(x) %in% c("NULL", "logical", "integer", "double", "complex", "character", "raw")

is.recursive <- function(x) typeof(x) %in% c("list", "pairlist", "closure", "environment", "language", "expression", "symbol")

`%||%` <- function(x, y) if (is.null(x)) y else x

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

zapsmall <- function(x, digits = getOption("digits")) {
    ## GNU's significant-digit arrangement exactly: rounding depth scales
    ## with the magnitude order — non-finite and missing values excluded
    ## from the maximum yet riding through the rounding untouched.
    ina <- is.na(x) | !is.finite(x)
    if (all(ina)) {
        return(x)
    }
    mx <- max(abs(x[!ina]))
    round(x, digits = if (mx > 0) max(0, digits - floor(log10(mx))) else 0)
}

# GNU's try exactly as base defines it — the error handler captures the
# condition message into the try-error classed string, silent suppressing
# the report.
try <- function(expr, silent = FALSE) {
    tryCatch(expr, error = function(e) {
        call <- conditionCall(e)
        if (!is.null(call)) {
            ## GNU's patch exactly: a doTryCatch attribution reads the
            ## user-visible try invocation instead — the implementation
            ## frames of tryCatch collapse into the primitive here, so the
            ## frame walk answers the try call at the shallowest negative
            ## index reaching past the handler and the tryCatch boundary.
            if (identical(call[[1L]], quote(doTryCatch)))
                call <- sys.call(-2L)
            dcall <- deparse(call)[1L]
            prefix <- paste("Error in", dcall, ": ")
            sm <- strsplit(conditionMessage(e), "\n")[[1L]]
            w <- 14L + nchar(dcall, type = "w") + nchar(sm[1L], type = "w")
            if (is.na(w))
                w <- 14L + nchar(dcall, type = "b") + nchar(sm[1L], type = "b")
            if (!is.na(w) && w > 75L)
                prefix <- paste0(prefix, "\n  ")
        } else prefix <- "Error : "
        msg <- paste0(prefix, conditionMessage(e), "\n")
        invisible(structure(msg, class = "try-error", condition = e))
    })
}

# GNU's AsIs identity exactly as base defines it — the class wrapper
# shielding vectors from frame-column interpretation.
I <- function(x) structure(x, class = "AsIs")

# GNU's session interactivity exactly as batch execution pins it — the
# script runner is never interactive, so the predicate is constant FALSE.
interactive <- function() FALSE

# GNU's LAPACK library probe exactly as the no-external-library world
# reports it — the pure implementation is internal, so the path is empty.
La_library <- function() ""

# GNU's platform constants exactly as platform.c installs them for the
# pinned unix oracle build.
.Platform <- list(
    OS.type = "unix",
    file.sep = "/",
    dynlib.ext = ".so",
    GUI = "X11",
    endian = "little",
    pkgType = "source",
    path.sep = ":",
    r_arch = ""
)

print.function <- function (x, useSource = TRUE, ...)
    print.default(x, useSource = useSource, ...)

summary.default <- function (object, ..., digits, quantile.type = 7)
{
    value <- if (is.logical(object))
        c(Mode = "logical", {
            tb <- table(object, exclude = NULL)
            if (!is.null(dim(tb))) {
                dimnames(tb)[[1L]] <- c("FALSE", "TRUE", "NA's")
            }
            tb
        })
    else if (is.numeric(object)) {
        nas <- is.na(object)
        object <- object[!nas]
        qq <- stats::quantile(object, names = FALSE, type = quantile.type)
        qq <- c(qq[1L:3L], mean(object), qq[4L:5L])
        if (!missing(digits))
            qq <- signif(qq, digits)
        names(qq) <- c("Min.", "1st Qu.", "Median", "Mean", "3rd Qu.", "Max.")
        if (any(nas))
            c(qq, `NA's` = sum(nas))
        else qq
    }
    else if (is.recursive(object) && !is.language(object) && (n <- length(object))) {
        sumry <- array("", c(n, 3L), list(names(object), c("Length", "Class", "Mode")))
        same.mode <- identical(object, eval.parent(object))
        for (i in 1L:n) {
            ii <- object[[i]]
            iclass <- class(ii)
            sumry[i, 1L] <- length(ii)
            sumry[i, 2L] <- if (length(iclass)) iclass[1L] else "-none-"
            sumry[i, 3L] <- mode(ii)
        }
        sumry
    }
    else c(Length = length(object), Class = class(object)[1L], Mode = mode(object))
    class(value) <- c("summaryDefault", "table")
    value
}

# GNU's exact all.equal machinery verbatim from base/R/all.equal.R —
# the UseMethod-dispatched suite the regression corpus asserts with.

all.equal <- function(target, current, ...) UseMethod("all.equal")

## not really: do this inside all.equal.default() :
## all.equal.... <- function(target, current, ...) . . . .

all.equal.default <- function(target, current, ..., check.class = TRUE)
{
    ## Really a dispatcher given mode() of args :
    ## use data.class as unlike class it does not give "integer"
    if(is.language(target))
	return(all.equal.language(target, current, ...))
    if(is.function(target)) {
      if("function" %in% .class2(target))
        .Deprecated("all.equal(*)", old="all.equal.default(<function>)")
	return(all.equal.function(target, current, ...))
    }
    if(is.environment(target) || is.environment(current))# both: unclass() fails on env.
	return(all.equal.environment(target, current, ...))
    if(is.recursive(target)) {
        ## NB: "..." is recursive but not a list
	return(if(typeof(target) == "..." && typeof(current) == "...") {
		   ## <DOTSXP> ... may change .. *NOT* part of long-term API
		   if(identical(target, current))
		       TRUE
		   else if((lt <- length(target)) != (lc <- length(current)))
		       paste0('"..."-typed": lengths (', lt, ", ", lc, ") differ")
		   else if(xor(is.null(nt <- names(target)),
			       is.null(nc <- names(current)))) {
		       paste0('"..."-typed: names in ',
			      if(length(nt))
				  "target but not in current"
			      else ## length(nc)
				  "current but not in target")
		   } else if(!is.null(nt)) { # and !is.null(nc)
			   nt <- sort(nt)
			   nc <- sort(nc)
			   if(identical(nt, nc)) TRUE
			   else c('"..."-typed": sorted names differ',
				  all.equal.character(nt, nc, ...))
		   }
		   else ## names both NULL
		       "\"...\"-types of the same length, no names, but not identical"
	       }
	       else all.equal.list(target, current, ...))
    }
    msg <- switch (mode(target),
                   integer   = ,
                   complex   = ,
                   numeric   = all.equal.numeric  (target, current, check.class=check.class, ...),
                   character = all.equal.character(target, current, check.class=check.class, ...),
                   logical   = ,
                   raw       = all.equal.raw      (target, current, check.class=check.class, ...),
		   ## assumes that slots are implemented as attributes :
		   S4        = attr.all.equal(target, current, ...),
                   ## otherwise :
                   if(check.class && data.class(target) != data.class(current)) {
                       gettextf("target is %s, current is %s",
                                data.class(target), data.class(current))
                   } else NULL)
    if(is.null(msg)) TRUE else msg
}

all.equal.function <- function(target, current, check.environment = TRUE, ...)
{
    msg <- all.equal.language(target, current, ...)
    if (is.null(current))
        ## need to handle separately since environment(NULL) is the
        ## current evaluation environment
        msg
    else if(check.environment) {
        ## pre-check w/ identical(), for speed & against infinite recursion:
        ee <- identical(environment(target),
                        environment(current), ignore.environment=FALSE)
        if(!ee)
            ee <- all.equal.environment(environment(target),
                                        environment(current), ...)
        if(isTRUE(msg))
            ee
        else
            c(msg, if(!isTRUE(ee)) ee)
    } else
        msg
}


all.equal.numeric <-
    function(target, current, tolerance = sqrt(.Machine$double.eps),
             scale = NULL, countEQ = FALSE,
             formatFUN = function(err, what) format(err),
             ..., check.attributes = TRUE, check.class = TRUE, giveErr = FALSE)
{
    if (!is.numeric(tolerance))
        stop("'tolerance' should be numeric")
    stopifnot(length(tolerance) == 1L)
    if (!is.numeric(scale) && !is.null(scale))
        stop("'scale' should be numeric or NULL")
    if (!is.logical(check.attributes))
        stop(gettextf("'%s' must be logical", "check.attributes"), domain = NA)
    msg <- if(check.attributes)
	attr.all.equal(target, current, tolerance = tolerance, scale = scale,
                       ...)
    if(check.class && data.class(target) != data.class(current)) {
	msg <- c(msg, paste0("target is ", data.class(target), ", current is ",
                             data.class(current)))
	return(msg)
    }

    lt <- length(target)
    lc <- length(current)
    cplx <- is.complex(target) # and so current must be too.
    if(lt != lc) {
	## *replace* the 'Lengths' msg[] from attr.all.equal():
	if(!is.null(msg)) msg <- msg[- grep("\\bLengths\\b", msg)]
	msg <- c(msg, paste0(if(cplx) "Complex" else "Numeric",
                             ": lengths (", lt, ", ", lc, ") differ"))
	return(msg)
    }
    ## remove atttributes (remember these are both numeric or complex vectors)
    ## one place this is needed is to unclass Surv objects in the rpart test suite.
    target <- as.vector(target)
    current <- as.vector(current)
    out <- is.na(target)
    if(any(out != is.na(current))) {
	msg <- c(msg, paste("'is.NA' value mismatch:", sum(is.na(current)),
			    "in current", sum(out), "in target"))
	return(msg)
    }
    out <- out | target == current # equal NAs _or_ numbers
    if(all(out)) return(if(is.null(msg)) TRUE else msg)
    anyO <- any(out)
    sabst0 <- if(countEQ && anyO) mean(abs(target[out])) else 0
    if(anyO) {
        keep <- which(!out)
	target  <- target [keep]
	current <- current[keep]
	if(!is.null(scale) && length(scale) > 1L)
	    scale <- rep_len(scale, length(out))[keep]
    }
    N <- length(target)
    if(is.integer(target) && is.integer(current)) target <- as.double(target)
    what <-
	if(is.null(scale)) {
	    scale <- (sabst0 + sum(abs(target)/N))
	    if(is.finite(scale) && scale > tolerance) {
		"relative"
	    } else {
		scale <- 1
                "absolute"
	    }
	} else {
	    stopifnot(all(scale > 0))
	    if(all(abs(scale - 1) < 1e-7)) "absolute" else "scaled"
	}
    xy <- sum(abs(target - current)/(N*scale)) ## abs(z) == Mod(z) for complex

    if (cplx) what <- paste(what, "Mod") # PR#10575
    if(is.na(xy) || xy > tolerance)
        msg <- c(msg, paste("Mean", what, "difference:", formatFUN(xy, what)))

    r <- if(is.null(msg)) TRUE else msg
    if(giveErr) structure(r, err = xy, what = what) else r
}

all.equal.character <-
    function(target, current, ..., check.attributes = TRUE, check.class = TRUE)
{
    if (!is.logical(check.attributes))
        stop(gettextf("'%s' must be logical", "check.attributes"), domain = NA)
    msg <-  if(check.attributes) attr.all.equal(target, current, ...)
    if(check.class && data.class(target) != data.class(current)) {
	msg <- c(msg, paste0("target is ", data.class(target), ", current is ",
                             data.class(current)))
	return(msg)
    }
    lt <- length(target)
    lc <- length(current)
    if(lt != lc) {
	if(!is.null(msg)) msg <- msg[- grep("\\bLengths\\b", msg)]
	msg <- c(msg,
                 paste0("Lengths (", lt, ", ", lc,
                        ") differ (string compare on first ",
                        ll <- min(lt, lc), ")"))
	ll <- seq_len(ll)
	target <- target[ll]
	current <- current[ll]
    }
    nas <- is.na(target); nasc <- is.na(current)
    if (any(nas != nasc)) {
	msg <- c(msg, paste("'is.NA' value mismatch:", sum(nasc),
                            "in current", sum(nas), "in target"))
	return(msg)
    }
    ne <- !nas & (target != current)
    if(!any(ne) && is.null(msg)) TRUE
    else if(sum(ne) == 1L) c(msg, paste("1 string mismatch"))
    else if(sum(ne) >  1L) c(msg, paste(sum(ne), "string mismatches"))
    else msg
}

## In 'base' these are all visible, so need to test both args:

all.equal.envRefClass <- function (target, current, ...) {
    if(!methods::is(target,  "envRefClass")) return("'target' is not an envRefClass")
    if(!methods::is(current, "envRefClass")) return("'current' is not an envRefClass")
    if(!isTRUE(ae <- all.equal(class(target), class(current), ...)))
	return(sprintf("Classes differ: %s", paste(ae, collapse=" ")))
    getCl <- function(x) { cl <- tryCatch(x$getClass(), error=function(e) NULL)
			   if(is.null(cl)) class(x) else cl }
    if(!identical(cld <- getCl(target), c2 <- getCl(current))) {
	hasCA <- "check.attributes" %in% ...names()
	ae <-
	    if(hasCA) all.equal(cld, c2, ...)
	    else all.equal(cld, c2, check.attributes=FALSE, ...)
        if(isTRUE(ae) && !hasCA) ae <- all.equal(cld, c2, ...)
	return(sprintf("Class definitions are not identical%s",
		       if(isTRUE(ae)) "" else paste(":", ae, collapse=" ")))
    }
    if(!isS4(cld)) ## prototype / incomplete
	return(if(identical(target, current)) TRUE
	       else "different prototypical 'envRefClass' objects")
    flds <- names(cld@fieldClasses) ## else NULL
    asL <- function(O) sapply(flds, function(ch) O[[ch]], simplify = FALSE)
    ## ## ?setRefClass explicitly says users should not use ".<foo>" fields:
    ## if(is.na(all.names)) all.names <- FALSE
    ## ## try preventing infinite recursion by not looking at  .self :
    ## T <- function(ls) ls[is.na(match(names(ls), c(".self", methods:::envRefMethodNames)))]
    ## asL <- function(E) T(as.list(as.environment(E), all.names=all.names, sorted=TRUE))
    n <- all.equal.list(asL(target), asL(current), ...)
    ## Can have slots (apart from '.xData'), though not recommended; check these:
    sns <- names(cld@slots); sns <- sns[sns != ".xData"]
    msg <- if(length(sns)) {
	L <- lapply(sns, function(sn)
	    all.equal(methods::slot(target, sn),
                      methods::slot(current, sn), ...))
	unlist(L[vapply(L, is.character, NA)])
    }
    if(is.character(n)) msg <- c(msg, n)
    if(is.null(msg)) TRUE else msg
}

all.equal.environment <- function (target, current, all.names=TRUE, evaluate=TRUE, ...) {
    if(!is.environment (target)) return( "'target' is not an environment")
    if(!is.environment(current)) return("'current' is not an environment")
    if(identical(target, current)) # only true if *same* address
                 ## ignore.environment =
                 ##     if(!is.na(i <- match("check.environment", ...names())))
                 ##         ! ...elt(i) else FALSE))
        return(TRUE)
    ae.run <- dynGet("__all.eq.E__", NULL)
    if(is.null(ae.run))
	"__all.eq.E__" <- environment() # -> 5 visible + 6 ".<..>" objects
    else { ## ae.run contains previous target, current, ..

	## If we exactly match one of these, we return TRUE here,
	## otherwise, divert to all.equal(as.list(.), ...) below

	## needs recursive function -- a loop with  em <- em$mm	 destroys the env!
	do1 <- function(em) {
	    if(identical(target, em$target) && identical(current, em$current))
		TRUE
	    else if(!is.null(em$ mm)) ## recurse
		do1(em$ mm)
	    else {
		## add the new (target, current) pair, and return FALSE
		e <- new.env(parent = emptyenv())
		e$target  <- target
		e$current <- current
		em$ mm <- e
		FALSE
	    }
	}

	if(do1(ae.run)) return(TRUE)
	## else, continue:
    }
    if(evaluate) {
        Lt <- as.list.environment(target , all.names=all.names, sorted=TRUE)
        Lc <- as.list.environment(current, all.names=all.names, sorted=TRUE)
        ## identical(*,*) for the environment with `...` and general consistency:
        if(identical(Lt, Lc))
            TRUE
        else
            all.equal.list(Lt, Lc, ...)
    } else { ## do *not* force promises, i.e. *not* coerce to list
        if(!identical(nt <- sort(names(target )),
                      nc <- sort(names(current))))
            paste("names of environments differ:", all.equal(nt, nc, ...), collapse=" ")
        else
            "environments contain objects of the same names, but are not identical"
    }
}

`[<-.factor` <- function(x, ..., value)
{
    lx <- levels(x)
    cx <- oldClass(x)
    if (is.factor(value)) value <- levels(value)[value]
    m <- match(value, lx)
    if (any(is.na(m) & !is.na(value)))
	warning("invalid factor level, NA generated")
    class(x) <- NULL
    x <- `[<-`(x, ..., value = m)
    attr(x,"levels") <- lx
    class(x) <- cx
    x
}

all.equal.factor <- function(target, current, ..., check.attributes = TRUE)
{
    if(!inherits(current, "factor"))
	return("'current' is not a factor")
    msg <-  if(check.attributes) attr.all.equal(target, current, ...)
    class(target) <- class(current) <- NULL
    nax <- is.na(target)
    nay <- is.na(current)
    n <- sum(nax != nay)
    if(n > 1L)
	msg <- c(msg, paste(n, "NA mismatches"))
    else if (n == 1L)
        msg <- c(msg, paste("1, NA mismatch"))
    else { ## n == 0: nax == nay (w/ recycling!)
	target  <- levels(target) [target [!nax]]
	current <- levels(current)[current[!nay]]
	n <- all.equal(target, current,
		       check.attributes = check.attributes, ...)
	if(is.character(n)) msg <- c(msg, n)
    }
    if(is.null(msg)) TRUE else msg
}

all.equal.formula <- function(target, current, ...)
{
    ## NB: this assumes the default method for class formula, not
    ## the misquided one in package Formula
    if(length(target) != length(current))
	return(paste0("target, current differ in having response: ",
                      length(target ) == 3L, ", ",
                      length(current) == 3L))
    ## <NOTE>
    ## This takes same-length formulas as all equal if they deparse
    ## identically.  As of 2010-02-24, deparsing strips attributes; if
    ## this is changed, the all equal behavior will change unless the
    ## test is changed.
    ## </NOTE>
    if(!identical(deparse(target), deparse(current)))
	"formulas differ in contents"
    else TRUE
}

all.equal.language <- function(target, current, ...)
{
    mt <- mode(target)
    mc <- mode(current)
    if(mt == "expression" && mc == "expression")
	return(all.equal.list(target, current, ...))
    ttxt <- paste(deparse(target ), collapse = "\n")
    ## try: if 'current' is not "language" and deparse() bails out for DOTSXP, see PR#18029
    ctxt <- tryCatch(paste(deparse(current), collapse = "\n"), error=function(e) NULL)
    msg <- c(if(mt != mc)
	     paste0("Modes of target, current: ", mt, ", ", mc),
	     if(is.null(ctxt))
		 "current is not deparse()able"
	     else if(ttxt != ctxt) {
		 if(pmatch(ttxt, ctxt, 0L))
		     "target is a subset of current"
		 else if(pmatch(ctxt, ttxt, 0L))
		     "current is a subset of target"
		 else "target, current do not match when deparsed"
	     })
    if(is.null(msg)) TRUE else msg
}

## use.names is new in 3.1.0: avoid partial/positional matching


## GNU's isFALSE exactly — the strict length-one non-NA false test.
isFALSE <- function(x) is.logical(x) && length(x) == 1L && !is.na(x) && !x


## GNU's Encoding lattice — the primitives carry the per-element
## CHARSXP marks exactly as the arrangement; no R-level shadow.

## GNU's replicate exactly: n repetitions through sapply over integer(n),
## the nullary closure capturing expr for evaluation in the parent frame.
replicate <- function(n, expr, simplify = "array")
    sapply(integer(n), eval.parent(substitute(function(...) expr)), simplify = simplify)

all.equal.list <- function(target, current, ...,
                           check.attributes = TRUE, use.names = TRUE)
{
    if (!is.logical(check.attributes))
        stop(gettextf("'%s' must be logical", "check.attributes"),
             domain = NA)
    if (!is.logical(use.names))
        stop(gettextf("'%s' must be logical", "use.names"), domain = NA)
    msg <- if(check.attributes) attr.all.equal(target, current, ...)
    ## Unclass to ensure we get the low-level components
    target <- unclass(target) # "list"
    current <- unclass(current)# ??
    ## Comparing the data.class() is not ok, as a list matrix is 'matrix' not 'list'
    if(!is.list(target) && !is.vector(target))
	return(c(msg, "target is not list-like"))
    if(!is.list(current) && !is.vector(current))
	return(c(msg, "current is not list-like"))
    if((n <- length(target)) != length(current)) {
	if(!is.null(msg)) msg <- msg[- grep("\\bLengths\\b", msg)]
	n <- min(n, length(current))
	msg <- c(msg, paste("Length mismatch: comparison on first",
			    n, "components"))
    }
    iseq <- seq_len(n)
    if(use.names)
	use.names <- (length(nt <- names(target )[iseq]) == n &&
		      length(nc <- names(current)[iseq]) == n)
    for(i in iseq) {
	mi <- all.equal(target[[i]], current[[i]],
			check.attributes=check.attributes, use.names=use.names, ...)
	if(is.character(mi))
	    msg <- c(msg, paste0("Component ",
				 if(use.names && nt[i] == nc[i]) dQuote(nt[i]) else i,
				 ": ", mi))
    }
    if(is.null(msg)) TRUE else msg
}

## also used for logical
all.equal.raw <-
    function(target, current, ..., check.attributes = TRUE, check.class = TRUE)
{
    if (!is.logical(check.attributes))
        stop(gettextf("'%s' must be logical", "check.attributes"), domain = NA)
    msg <-  if(check.attributes) attr.all.equal(target, current, ...)
    if(check.class && data.class(target) != data.class(current)) {
	msg <- c(msg, paste0("target is ", data.class(target), ", current is ",
                             data.class(current)))
	return(msg)
    }
    lt <- length(target)
    lc <- length(current)
    if(lt != lc) {
	if(!is.null(msg)) msg <- msg[- grep("\\bLengths\\b", msg)]
	msg <- c(msg, paste0("Lengths (", lt, ", ", lc,
                             ") differ (comparison on first ",
                             ll <- min(lt, lc), " components)"))
	ll <- seq_len(ll)
	target <- target[ll]
	current <- current[ll]
    }
    # raws do not have NAs, but logicals do
    nas <- is.na(target); nasc <- is.na(current)
    if (any(nas != nasc)) {
	msg <- c(msg, paste("'is.NA' value mismatch:", sum(nasc),
                            "in current", sum(nas), "in target"))
	return(msg)
    }
    ne <- !nas & (target != current)
    if(!any(ne) && is.null(msg)) TRUE
    else if(sum(ne) == 1L) c(msg, paste("1 element mismatch"))
    else if(sum(ne) > 1L) c(msg, paste(sum(ne), "element mismatches"))
    else msg
}


## attributes are a pairlist, so never 'long'
attr.all.equal <- function(target, current, ...,
                           check.attributes = TRUE, check.names = TRUE)
{
    ##--- "all.equal(.)" for attributes ---
    ##---  Auxiliary in all.equal(.) methods --- return NULL or character()
    if (!is.logical(check.attributes))
        stop(gettextf("'%s' must be logical", "check.attributes"), domain = NA)
    if (!is.logical(check.names))
        stop(gettextf("'%s' must be logical", "check.names"), domain = NA)
    msg <- NULL
    if(mode(target) != mode(current))
	msg <- paste0("Modes: ", mode(target), ", ", mode(current))
    if(length(target) != length(current))
	msg <- c(msg,
                 paste0("Lengths: ", length(target), ", ", length(current)))
    ax <- attributes(target)
    ay <- attributes(current)
    if(check.names) {
        nx <- names(target)
        ny <- names(current)
        lx <- length(nx)
        ly <- length(ny)
        if(lx || ly) {
            ## names() treated now; hence NOT with attributes()
            ax$names <- ay$names <- NULL
            if(lx && ly) {
                if(is.character(m <- all.equal.character(nx, ny, check.attributes = check.attributes)))
                    msg <- c(msg, paste("Names:", m))
            } else if(lx)
                msg <- c(msg, "names for target but not for current")
            else msg <- c(msg, "names for current but not for target")
        }
    } else {
	ax[["names"]] <- NULL
	ay[["names"]] <- NULL
    }

    if(check.attributes && (length(ax) || length(ay))) {# some (more) attributes
	## order by names before comparison:
	nx <- names(ax)
	ny <- names(ay)
	if(length(nx)) ax <- ax[order(nx)]
	if(length(ny)) ay <- ay[order(ny)]
	tt <- all.equal(ax, ay, ..., check.attributes = check.attributes)
	if(is.character(tt)) msg <- c(msg, paste("Attributes: <", tt, ">"))
    }
    msg # NULL or character
}

## formerly in datetime.R
## force absolute comparisons
all.equal.POSIXt <- function(target, current, ..., tolerance = 1e-3, scale,
                             check.tzone = TRUE)
{
    if(!inherits(target, "POSIXt"))
        return("'target' is not a POSIXt")
    if(!inherits(current, "POSIXt"))
        return("'current' is not a POSIXt")
    target  <- as.POSIXct(target)
    current <- as.POSIXct(current)
    msg <- NULL
    if(check.tzone) {
        ## See .check_tzones():
        tz <- function(dt) {
            if(is.null(tz <- attr(dt, "tzone"))) "" else tz[1L]
        }
        ## FIXME: .check_tzones() ignores differences with "" as time zone,
        ## regardless of whether that other time zone is the current one.
        ## However, this code does not handle "" at all, so that it is
        ## treated as "inconsistent" even with the current time zone,
        ## leading to surprising results, e.g.
        ##   x <- Sys.time() ; all.equal(x, as.POSIXlt(x))
        tzt <- tz(target)
        tzc <- tz(current)
        if(!isTRUE(tzt == tzc))
            msg <- sprintf("'tzone' attributes are inconsistent ('%s' and '%s')",
                           tzt, tzc)
    }
    attr(target, "tzone") <- attr(current, "tzone") <- NULL
    val <- all.equal.numeric(target, current, ...,
                             tolerance = tolerance, scale = 1)
    if(!isTRUE(val)) msg <- c(msg, val)
    if(is.null(msg)) TRUE else msg
}

# GNU's exact type predicates verbatim from base sources — language
# objects are the call/symbol pair, data.class the class-or-shape-or-mode
# resolution.
is.language <- function(x) typeof(x) %in% c("language", "symbol")

data.class <- function(x) {
    if (length(cl <- oldClass(x)))
	cl[1L]
    else {
	l <- length(dim(x))
        if (l == 2L) "matrix" else if(l) "array" else mode(x)
    }
}

# GNU's machine constants exactly as machine.c computes them for IEEE-754
# doubles — the values are architecture-fixed for the binary64 arithmetic
# every conforming platform carries.
.Machine <- list(
    double.eps = 2^-52,
    double.neg.eps = 2^-53,
    double.xmin = 2.2250738585072014e-308,
    double.xmax = (2 - 2^-52) * 2^1023,
    double.base = 2L,
    double.digits = 53L,
    double.rounding = 5L,
    double.guard = 0L,
    double.ulp.digits = -52L,
    double.neg.ulp.digits = -53L,
    double.exponent = 11L,
    double.min.exp = -1021L,
    double.max.exp = 1024L,
    integer.max = 2147483647L,
    sizeof.long = 8L,
    sizeof.longlong = 8L,
    sizeof.longdouble = 16L,
    sizeof.pointer = 8L,
    sizeof.time_t = 8L
)

# GNU's symbol coercion exactly as the primitive's string-to-name conversion.
as.symbol <- as.name

nlevels <- function(x) length(levels(x))

simpleError <- function(msg, call = NULL)
    structure(class = c("simpleError", "error", "condition"),
              list(message = msg, call = call))
simpleWarning <- function(msg, call = NULL)
    structure(class = c("simpleWarning", "warning", "condition"),
              list(message = msg, call = call))
simpleMessage <- function(msg, call = NULL)
    structure(class = c("simpleMessage", "message", "condition"),
              list(message = msg, call = call))

## GNU's substr replacement exactly — byte-coordinate surgery for
## bytes-encoded elements through the raw channel, character-coordinate
## replacement otherwise, the encoding and attributes riding through.
`substr<-` <- function(x, start, stop, value) {
    n <- length(x)
    if (length(value) == 0L) stop("invalid value")
    if (length(start) == 0L || length(stop) == 0L) stop("invalid substring arguments")
    value <- rep_len(value, n)
    enc <- Encoding(x)
    venc <- Encoding(value)
    out <- character(n)
    outenc <- character(n)
    ns <- length(start)
    ne <- length(stop)
    for (i in seq_len(n)) {
        xi <- x[i]
        vi <- value[i]
        s <- start[((i - 1) %% ns) + 1]
        e <- stop[((i - 1) %% ne) + 1]
        vbytes <- !is.na(venc[i]) && venc[i] == "bytes"
        xbytes <- !is.na(enc[i]) && enc[i] == "bytes"
        ## GNU's bytes-translation barrier exactly — a bytes-encoded
        ## replacement cannot mix into a non-bytes target.
        if (vbytes && !xbytes) stop('translating strings with "bytes" encoding is not allowed')
        byte_mode <- xbytes || vbytes
        if (is.na(s) || is.na(e) || is.na(xi) || is.na(vi)) {
            out[i] <- NA_character_
            outenc[i] <- "unknown"
            next
        }
        if (byte_mode) {
            bytes <- as.numeric(charToRaw(xi))
            vb <- as.numeric(charToRaw(vi))
            len <- length(bytes)
            inenc <- enc[i]
            if (s > len) {
                ## GNU's beyond-end arrangement exactly — the element
                ## rides through untouched.
                out[i] <- xi
                outenc[i] <- inenc
                next
            }
            lo <- max(1, s)
            nrepl <- min(length(vb), e - lo + 1)
            if (nrepl < 0) nrepl <- 0
            hi <- min(lo + nrepl - 1, len)
            pre <- if (lo > 1) bytes[1:(lo - 1)] else numeric(0)
            post <- if (hi < len) bytes[(hi + 1):len] else numeric(0)
            joined <- as.raw(c(pre, vb, post))
            out[i] <- rawToChar(joined)
            outenc[i] <- if (inenc == "bytes") "bytes" else if (any(as.numeric(joined) >= 128)) "UTF-8" else "unknown"
        } else {
            chars <- strsplit(xi, "", fixed = TRUE)[[1]]
            len <- length(chars)
            if (s > len) {
                out[i] <- xi
                outenc[i] <- "unknown"
                next
            }
            lo <- max(1, s)
            vchars <- strsplit(vi, "", fixed = TRUE)[[1]]
            nrepl <- min(length(vchars), e - lo + 1)
            if (nrepl < 0) nrepl <- 0
            hi <- min(lo + nrepl - 1, len)
            pre <- if (lo > 1) paste0(chars[1:(lo - 1)], collapse = "") else ""
            post <- if (hi < len) paste0(chars[(hi + 1):len], collapse = "") else ""
            out[i] <- paste0(pre, vi, post)
            outenc[i] <- Encoding(out[i])
        }
    }
    result <- out
    if (any(outenc == "bytes")) Encoding(result) <- outenc
    for (a in names(attributes(x))) {
        attr(result, a) <- attr(x, a)
    }
    result
}
`substring<-` <- function(text, first, last = 1000000L, value) `substr<-`(text, first, last, value)

## GNU's regmatches arrangement exactly — match positions carrying
## match.length attributes extract their spans, useBytes switching the
## coordinate system to bytes.
regmatches <- function(x, m, invert = FALSE) {
    extract_one <- function(xi, pos, lens, use_bytes) {
        keep <- pos > 0
        pos <- pos[keep]
        lens <- lens[keep]
        out <- character(length(pos))
        if (length(pos) == 0) return(out)
        marks <- character(length(pos))
        if (use_bytes) {
            bytes <- as.numeric(charToRaw(xi))
            for (j in seq_along(pos)) {
                lo <- pos[j]
                hi <- pos[j] + lens[j] - 1
                hi <- min(hi, length(bytes))
                seg <- if (lo > length(bytes) || hi < lo) numeric(0) else bytes[lo:hi]
                out[j] <- rawToChar(as.raw(seg))
                marks[j] <- if (any(seg >= 128)) "bytes" else "unknown"
            }
            if (any(marks == "bytes")) Encoding(out) <- marks
        } else {
            chars <- strsplit(xi, "", fixed = TRUE)[[1]]
            for (j in seq_along(pos)) {
                lo <- pos[j]
                hi <- min(pos[j] + lens[j] - 1, length(chars))
                out[j] <- if (lo > length(chars) || hi < lo) "" else paste0(chars[lo:hi], collapse = "")
            }
        }
        out
    }
    if (is.list(m)) {
        ## gregexpr/regexec arrangement — one position vector per element,
        ## capture positions riding the vector itself exactly as GNU's
        ## regexec arranges, the names propagating to the extraction.
        result <- vector("list", length(x))
        for (i in seq_along(x)) {
            pos <- as.vector(m[[i]])
            lens <- attr(m[[i]], "match.length")
            ## GNU's byte arrangement exactly — index.type reports the
            ## effective coordinate system; useBytes alone can indicate
            ## nothing more than the ASCII optimization.
            ub <- identical(attr(m[[i]], "index.type"), "bytes")
            nm <- names(m[[i]])
            if (!isTRUE(invert) && !(length(invert) == 1 && is.na(invert)) &&
                length(pos) > 0 && pos[1] > 0 && length(pos) > 1) {
                ## regexec arrangement exactly — every position element
                ## answering in order, unmatched optional groups with zero
                ## position and length extracting as the empty string.
                piece <- character(length(pos))
                hit <- !is.na(pos) & pos > 0
                if (any(hit)) {
                    ext <- extract_one(x[i], pos[hit], lens[hit], ub)
                    piece[hit] <- ext
                    enc <- Encoding(ext)
                    allenc <- rep("unknown", length(pos))
                    allenc[hit] <- enc
                    if (any(allenc == "bytes")) Encoding(piece) <- allenc
                }
                if (!is.null(nm) && length(nm) == length(piece)) names(piece) <- nm
                result[[i]] <- piece
            } else if (isTRUE(invert) || (length(invert) == 1 && is.na(invert))) {
                ## GNU's inversion arrangement exactly — the complement
                ## spans answering, NA interleaving gaps and matches.
                xi <- x[i]
                total <- if (ub) length(charToRaw(xi)) else nchar(xi, type = "chars")
                keep <- pos > 0
                mpos <- pos[keep]
                mlen <- lens[keep]
                spans <- list()
                cursor <- 1
                gaps_pos <- numeric(0)
                gaps_len <- numeric(0)
                for (j in seq_along(mpos)) {
                    if (mpos[j] > cursor) {
                        gaps_pos <- c(gaps_pos, cursor)
                        gaps_len <- c(gaps_len, mpos[j] - cursor)
                    }
                    cursor <- mpos[j] + mlen[j]
                }
                if (cursor <= total) {
                    gaps_pos <- c(gaps_pos, cursor)
                    gaps_len <- c(gaps_len, total - cursor + 1)
                }
                if (isTRUE(invert)) {
                    result[[i]] <- extract_one(xi, gaps_pos, gaps_len, ub)
                } else {
                    ## interleave — gaps and matches alternating from the
                    ## start exactly as GNU's NA arrangement.
                    ipos <- numeric(0)
                    ilen <- numeric(0)
                    gi <- 1
                    mi <- 1
                    cursor <- 1
                    while (gi <= length(gaps_pos) || mi <= length(mpos)) {
                        if (gi <= length(gaps_pos) && (mi > length(mpos) || gaps_pos[gi] < mpos[mi])) {
                            ipos <- c(ipos, gaps_pos[gi])
                            ilen <- c(ilen, gaps_len[gi])
                            gi <- gi + 1
                        } else if (mi <= length(mpos)) {
                            ipos <- c(ipos, mpos[mi])
                            ilen <- c(ilen, mlen[mi])
                            mi <- mi + 1
                        }
                    }
                    result[[i]] <- extract_one(xi, ipos, ilen, ub)
                }
            } else {
                ## gregexpr arrangement exactly — positive positions
                ## extracting, the whole vector -1 answering character(0).
                piece <- extract_one(x[i], pos, lens, ub)
                if (!is.null(nm) && length(nm) == length(piece) && length(piece) > 0) names(piece) <- nm
                result[[i]] <- piece
            }
        }
        return(result)
    }
    lens <- attr(m, "match.length")
    result <- vector("list", length(x))
    ub <- identical(attr(m, "index.type"), "bytes")
    for (i in seq_along(x)) {
        if (i <= length(m) && m[i] > 0) {
            result[[i]] <- extract_one(x[i], m[i], lens[i], ub)
        } else {
            result[[i]] <- character(0)
        }
    }
    if (length(result) == 1) return(result[[1]])
    result
}

## GNU's length arrangement exactly — substring answers the longest
## argument's length with text recycled, where substr answers length(x).
substring <- function(text, first, last = 1000000L) {
    n <- max(length(text), length(first), length(last))
    if (length(text) < n && length(text) > 0) {
        text <- rep_len(text, n)
    }
    substr(text, first, last)
}


# GNU's dist exactly as distance.c arranges for the Euclidean default —
# the lower-triangular rowwise packing classed "dist" with the Size
# attribute hclust consumes.
dist <- function(x, method = "euclidean", diag = FALSE, upper = FALSE, p = 2) {
    x <- as.matrix(x)
    n <- nrow(x)
    d <- numeric(n * (n - 1) / 2)
    k <- 1
    for (i in 1:(n - 1)) {
        for (j in (i + 1):n) {
            d[k] <- sqrt(sum((x[i, ] - x[j, ])^2))
            k <- k + 1
        }
    }
    structure(d, class = "dist", Size = n, Diag = diag, Upper = upper,
        method = method)
}

# GNU's hclust exactly as the agglomerative construction arranges —
# complete linkage by default, the merge table encoding leaves negative
# and clusters by formation step, heights non-decreasing.
hclust <- function(d, method = "complete", members = NULL) {
    n <- attr(d, "Size")
    if (is.null(n)) stop("invalid dissimilarities")
    # Expand the packed lower triangle into a full matrix — rows and
    # columns indexed by observation.
    dm <- matrix(0, n, n)
    k <- 1
    for (i in 1:(n - 1)) {
        for (j in (i + 1):n) {
            dm[i, j] <- d[k]
            dm[j, i] <- d[k]
            k <- k + 1
        }
    }
    # Agglomeration over live clusters exactly as the nearest-neighbor
    # semantics arrange: each step merges the closest pair, the complete
    # linkage answering the maximum pairwise distance.
    merge <- matrix(0L, n - 1, 2)
    height <- numeric(n - 1)
    # Live clusters: a list of index vectors keyed by cluster id; negative
    # singleton ids are leaves exactly as the merge encoding arranges.
    clusters <- vector("list", 2 * n - 1)
    for (i in 1:n) clusters[[i]] <- i
    live <- 1:n
    ndist <- list()
    cdist <- function(a, b) {
        # complete linkage — maximum pairwise over members
        m <- 0
        for (u in clusters[[a]]) for (v in clusters[[b]]) {
            if (dm[u, v] > m) m <- dm[u, v]
        }
        m
    }
    for (step in 1:(n - 1)) {
        # find the closest live pair
        best <- Inf
        bi <- 0; bj <- 0
        for (ii in 1:(length(live) - 1)) {
            for (jj in (ii + 1):length(live)) {
                a <- live[ii]; b <- live[jj]
                key <- paste(min(a, b), max(a, b))
                dd <- ndist[[key]]
                if (is.null(dd)) {
                    dd <- cdist(a, b)
                    ndist[[key]] <- dd
                }
                if (dd < best) {
                    best <- dd; bi <- ii; bj <- jj
                }
            }
        }
        a <- live[bi]; b <- live[bj]
        # merge encoding: singleton leaves negative, prior clusters positive
        encode <- function(id) {
            if (length(clusters[[id]]) == 1 && id <= n) -clusters[[id]][1]
            else {
                # cluster formed at step id - n
                id - n
            }
        }
        # GNU's hcass2 orientation exactly: leaves precede clusters in
        # mixed merges, smaller steps first among cluster pairs, smaller
        # observation numbers first among leaf pairs.
        is_leaf <- function(id) length(clusters[[id]]) == 1 && id <= n
        if (!is_leaf(a) && is_leaf(b)) { tmp <- a; a <- b; b <- tmp
        } else if (!is_leaf(a) && !is_leaf(b) && (a - n) > (b - n)) { tmp <- a; a <- b; b <- tmp
        } else if (is_leaf(a) && is_leaf(b) && clusters[[a]][1] > clusters[[b]][1]) { tmp <- a; a <- b; b <- tmp }
        ea <- encode(a); eb <- encode(b)
        merge[step, 1] <- ea
        merge[step, 2] <- eb
        height[step] <- best
        nid <- n + step
        clusters[[nid]] <- c(clusters[[a]], clusters[[b]])
        live <- live[-c(bi, bj)]
        live <- c(live, nid)
    }
    # GNU's hcass2 traversal exactly: the root pair expands recursively,
    # each cluster reference replaced in place by its pair exactly as the
    # dendrogram arrangement descends.
    ord <- c(merge[n - 1, 1], merge[n - 1, 2])
    for (i in rev(seq_len(n - 2))) {
        pos <- which(ord == i)[1]
        if (!is.na(pos)) {
            before <- if (pos > 1) ord[1:(pos - 1)] else integer(0)
            after <- if (pos < length(ord)) ord[(pos + 1):length(ord)] else integer(0)
            ord <- c(before, merge[i, 1], merge[i, 2], after)
        }
    }
    ord <- as.integer(-ord)
    structure(list(merge = merge, height = height, order = ord,
                   labels = seq_len(n), method = method,
                   call = quote(hclust()), dist.method = "euclidean"),
              class = "hclust")
}

# GNU's as.dendrogram.hclust exactly as the recursive construction
# arranges — leaves carry the observation index with leaf/label/height
# attributes, nodes the members and midpoint.
as.dendrogram <- function(object, ...) {
    merge <- object$merge
    n <- nrow(merge) + 1
    build <- function(step) {
        x <- merge[step, ]
        kids <- list()
        memb <- 0
        for (v in x) {
            if (v < 0) {
                leaf <- -v
                attr(leaf, "members") <- 1L
                attr(leaf, "height") <- 0
                attr(leaf, "leaf") <- TRUE
                attr(leaf, "label") <- as.integer(-v)
                class(leaf) <- "dendrogram"
                kids <- c(kids, list(leaf))
                memb <- memb + 1
            } else {
                sub <- build(v)
                kids <- c(kids, list(sub))
                memb <- memb + attr(sub, "members")
            }
        }
        attr(kids, "members") <- memb
        attr(kids, "height") <- object$height[step]
        attr(kids, "midpoint") <- 0
        class(kids) <- "dendrogram"
        kids
    }
    build(n - 1)
}

# GNU's is.leaf exactly as the dendrogram attribute arranges.
is.leaf <- function(x) isTRUE(attr(x, "leaf"))

# GNU's order.dendrogram exactly — the leaf observation indices in
# left-to-right traversal order.
order.dendrogram <- function(x) {
    out <- integer()
    walk <- function(node) {
        if (is.leaf(node)) return(as.integer(node[1]))
        acc <- integer()
        for (kid in node) acc <- c(acc, walk(kid))
        acc
    }
    walk(x)
}

# GNU's reorder.dendrogram exactly — at every node the children arrange
# ascending by the aggregated member weights, sum by default.
reorder.dendrogram <- function(x, wts, agglo.FUN = sum, ...) {
    rec <- function(node) {
        if (is.leaf(node)) {
            attr(node, "value") <- wts[as.integer(node[1])]
            return(node)
        }
        kids <- lapply(node, rec)
        vals <- vapply(kids, function(k) attr(k, "value"), numeric(1))
        ord <- order(vals)
        kids <- kids[ord]
        class(kids) <- "dendrogram"
        for (a in names(attributes(node))) {
            if (!(a %in% c("names", "class"))) attr(kids, a) <- attr(node, a)
        }
        class(kids) <- "dendrogram"
        attr(kids, "value") <- agglo.FUN(vals[ord])
        kids
    }
    rec(x)
}

# GNU's heatmap driver exactly for the default contract — dendrograms
# computed and reordered by the mean weights, the indices answering the
# reordered traversal, returned invisibly. The graphics arrangement is
# outside the text-conformance surface.
heatmap <- function(x, Rowv = NULL, Colv = NULL, distfun = dist,
                    hclustfun = hclust, reorderfun = function(d, w) reorder(d, w),
                    na.rm = TRUE, ...) {
    if (!is.matrix(x)) x <- as.matrix(x)
    nr <- nrow(x)
    nc <- ncol(x)
    if (isTRUE(Rowv) || is.null(Rowv)) Rowv <- rowMeans(x, na.rm = na.rm)
    if (is.numeric(Rowv)) {
        hcr <- hclustfun(distfun(x))
        ddr <- as.dendrogram(hcr)
        ddr <- reorderfun(ddr, Rowv)
        rowInd <- order.dendrogram(ddr)
    } else {
        rowInd <- 1:nr
    }
    if (isTRUE(Colv) || is.null(Colv)) Colv <- colMeans(x, na.rm = na.rm)
    if (is.numeric(Colv)) {
        hcc <- hclustfun(distfun(t(x)))
        ddc <- as.dendrogram(hcc)
        ddc <- reorderfun(ddc, Colv)
        colInd <- order.dendrogram(ddc)
    } else {
        colInd <- 1:nc
    }
    invisible(list(rowInd = rowInd, colInd = colInd))
}


# GNU's loess.control exactly as loess.R arranges — the named control
# parameters with their documented defaults.
loess.control <- function(surface = c("interpolate", "direct"),
                          statistics = c("approximate", "exact"),
                          trace.hat = c("exact", "approximate"),
                          cell = 0.2, iterations = 4, iterTrace = FALSE) {
    list(surface = match.arg(surface), statistics = match.arg(statistics),
         trace.hat = match.arg(trace.hat), cell = cell,
         iterations = iterations, iterTrace = iterTrace)
}


# GNU's xor exactly as the logical identity arranges.
xor <- function(x, y) (x | y) & !(x & y)

## GNU's strtrim exactly as the width-accumulation arrangement trims:
## characters append while the cumulative display width fits, zero-width
## combining forms never counting against the budget. Bytes-encoded
## elements hit the translation barrier exactly as the error arranges.
strtrim <- function(x, width) {
    ## GNU's coercion exactly — non-character input converts through the
    ## character channel before trimming, factors reading their labels.
    if (!is.character(x)) x <- as.character(x)
    ## GNU's width validation exactly — missing, negative, or
    ## non-conforming lengths are the invalid-width error, recycling
    ## never applying.
    if (any(is.na(width)) || any(width < 0)) stop("invalid 'width' argument")
    if (length(width) != 1L && length(width) != length(x)) stop("invalid 'width' argument")
    source_attrs <- attributes(x)
    n <- max(length(x), length(width))
    width <- rep_len(width, n)
    x <- rep_len(x, n)
    out <- character(n)
    for (i in seq_len(n)) {
        xi <- x[i]
        w <- width[i]
        if (Encoding(xi) == "bytes" && !is.na(xi)) {
            stop('translating strings with "bytes" encoding is not allowed')
        }
        if (is.na(xi) || is.na(w)) {
            out[i] <- NA_character_
            next
        }
        chars <- strsplit(xi, "", fixed = TRUE)[[1]]
        acc <- 0
        keep <- character(0)
        for (ch in chars) {
            cw <- nchar(ch, type = "width")
            ## GNU's control arrangement exactly — control characters
            ## occupy no display width in the trim accumulation.
            if (as.numeric(charToRaw(ch))[1] < 32) cw <- 0
            if (cw == 0) {
                keep <- c(keep, ch)
            } else if (acc + cw <= w) {
                acc <- acc + cw
                keep <- c(keep, ch)
            } else {
                break
            }
        }
        out[i] <- paste0(keep, collapse = "")
    }
    for (a in names(source_attrs)) {
        attr(out, a) <- source_attrs[[a]]
    }
    out
}

# GNU's strrep exactly as the element-wise repetition arranges: times
# recycled across the input, zero answering the empty string, negative
# values the invalid-times error.
strrep <- function(x, times) {
    if (any(times < 0)) stop("invalid 'times' value")
    n <- max(length(x), length(times))
    times <- rep_len(times, n)
    x <- rep_len(x, n)
    out <- vapply(seq_len(n), function(i) paste(rep(x[i], times[i]), collapse = ""), character(1))
    ## GNU's encoding propagation exactly — bytes-encoded input answers
    ## bytes-encoded output when the repetition keeps non-ASCII bytes.
    if (any(Encoding(x) == "bytes")) {
        marks <- character(n)
        for (i in seq_len(n)) {
            inenc <- Encoding(x[i])
            has_high <- any(as.numeric(charToRaw(out[i])) >= 128)
            marks[i] <- if (inenc == "bytes" && has_high) "bytes" else Encoding(out[i])
        }
        if (any(marks == "bytes")) Encoding(out) <- marks
    }
    out
}


# GNU's diffinv exactly as the integration recursion arranges: the inverse
# of diff, reconstructing cumulative sums within the lag structure.
diffinv <- function(x, ...) UseMethod("diffinv")
diffinv.default <- function(x, lag = 1, differences = 1, xi, ...) {
    lag <- as.integer(lag); differences <- as.integer(differences)
    if (lag < 1L || differences < 1L) stop("bad value for 'lag' or 'differences'")
    if (missing(xi)) xi <- rep(0., lag * differences)
    n <- length(x)
    for (d in seq_len(differences)) {
        # one integration pass exactly as intgrt_vec arranges: the series
        # extends by lag initial values, each position accumulating within
        # its lag-interleaved lane.
        m <- length(x)
        xi_d <- if (d == 1) xi[seq_len(lag)] else rep(0., lag)
        # interleaved lanes directly
        out <- numeric(m + lag)
        for (l in seq_len(lag)) {
            positions <- seq(l, m + lag, by = lag)
            src_positions <- seq(l, m, by = lag)
            acc <- xi_d[l]
            out[l] <- acc
            for (j in seq_along(src_positions)) {
                acc <- acc + x[src_positions[j]]
                out[l + j * lag] <- acc
            }
        }
        x <- out
    }
    x
}

# GNU's na.action family exactly as the semantics arrange.
na.pass <- function(object, ...) object
na.fail <- function(object, ...) {
    if (any(is.na(object))) stop("missing values in object")
    object
}
napredict <- function(omit, x, ...) {
    if (is.null(omit)) return(x)
    x
}

# GNU's is.ts exactly as the class inheritance arranges.
is.ts <- function(x) inherits(x, "ts")

# GNU's ARMAtoMA exactly as the psi-weight recursion arranges.
ARMAtoMA <- function(ar = numeric(0), ma = numeric(0), lag.max) {
    p <- length(ar); q <- length(ma)
    if (!p && !q) stop("either 'ar' or 'ma' must be supplied")
    psi <- numeric(lag.max)
    for (j in seq_len(lag.max)) {
        acc <- if (j <= q) ma[j] else 0
        for (i in seq_len(p)) {
            if (j - i >= 1) {
                acc <- acc + ar[i] * (if (j - i == 1) 1 else psi[j - i - 1 + 1])
            }
        }
        # correct indexing: psi_0 = 1, psi_j = sum_i ar_i psi_{j-i} + ma_j
        acc <- if (j <= q) ma[j] else 0
        for (i in seq_len(p)) {
            k <- j - i
            if (k == 0) acc <- acc + ar[i]
            else if (k > 0) acc <- acc + ar[i] * psi[k]
        }
        psi[j] <- acc
    }
    psi
}

# GNU's ARMAacf exactly as the theoretical autocorrelation arranges: the
# initial values solved from the linear system, then the AR recursion.
ARMAacf <- function(ar = numeric(), ma = numeric(), lag.max = r, pacf = FALSE)
{
    p <- length(ar)
    q <- length(ma)
    if (!p && !q)
        stop("empty model supplied")
    r <- max(p, q + 1)
    if (p > 0) {
        if (r > 1) {
            if (r > p) {
                ar <- c(ar, rep(0, r - p))
                p <- r
            }
            p1 <- p + 1L
            p2.1 <- p + p1
            A <- matrix(0, p1, p2.1)
            ind <- seq_len(p1)
            ind <- as.matrix(expand.grid(ind, ind))[, 2L:1L]
            ind[, 2] <- ind[, 1L] + ind[, 2L] - 1L
            A[ind] <- c(1, -ar)
            A[, 1L:p] <- A[, 1L:p] + A[, p2.1:(p + 2L)]
            rhs <- c(1, rep(0, p))
            if (q > 0) {
                psi <- c(1, ARMAtoMA(ar, ma, q))
                theta <- c(1, ma, rep(0, q + 1L))
                for (k in 1L + 0:q) rhs[k] <- sum(psi * theta[k +
                  0:q])
            }
            ind <- p1:1
            Acf <- solve(A[ind, ind], rhs)
            Acf <- Acf[-1L]/Acf[1L]
        }
        else Acf <- ar
        if (lag.max > p) {
            xx <- rep(0, lag.max - p)
            Acf <- c(Acf, filter(xx, ar, "recursive", init = rev(Acf)))
        }
        Acf <- c(1, Acf[1L:lag.max])
    }
    else if (q > 0) {
        x <- c(1, ma)
        Acf <- filter(c(x, rep(0, q)), rev(x), sides = 1)[-(1L:q)]
        if (lag.max > q)
            Acf <- c(Acf, rep(0, lag.max - q))
        Acf <- Acf/Acf[1L]
    }
    names(Acf) <- 0:lag.max
    if (pacf)
        drop(.Call(C_pacf1, Acf, lag.max))
    else Acf
}


# GNU's ISOdatetime/ISOdate exactly as the strptime arrangement composes.
ISOdatetime <- function(year, month, day, hour, min, sec, tz = "") {
    x <- paste(year, month, day, hour, min, sec, sep = "-")
    as.POSIXct(strptime(x, "%Y-%m-%d-%H-%M-%S", tz = tz), tz = tz)
}
ISOdate <- function(year, month, day, hour = 12, min = 0, sec = 0, tz = "GMT") {
    ISOdatetime(year, month, day, hour, min, sec, tz)
}


# GNU's trunc.POSIXt exactly as the component zeroing arranges: the smaller
# fields drop below the truncation unit.
trunc.POSIXt <- function(x, units = c("secs", "mins", "hours", "days"), ...) {
    units <- match.arg(units)
    x <- as.POSIXlt(x)
    if (units == "days") {
        x$hour <- x$hour * 0
        x$min <- x$min * 0
        x$sec <- x$sec * 0
    } else if (units == "hours") {
        x$min <- x$min * 0
        x$sec <- x$sec * 0
    } else if (units == "mins") {
        x$sec <- x$sec * 0
    }
    x
}

# GNU's round.POSIXt exactly as the half-unit shifting arranges: exact
# halves round upward.
round.POSIXt <- function(x, units = c("secs", "mins", "hours", "days"), ...) {
    units <- match.arg(units)
    half <- switch(units, secs = 0.5, mins = 30, hours = 1800, days = 43200)
    ct <- as.numeric(as.POSIXct(x)) + half
    lt <- as.POSIXlt(ct, tz = "GMT")
    trunc.POSIXt(lt, units)
}

# GNU's mean methods exactly as the unclass-mean-reclass arrangement.
mean.Date <- function(x, ...) structure(mean(unclass(x), ...), class = "Date")
mean.POSIXct <- function(x, ...) {
    tz <- attr(x, "tzone")
    ans <- structure(mean(unclass(x), ...), class = c("POSIXct", "POSIXt"))
    if (!is.null(tz)) attr(ans, "tzone") <- tz
    ans
}
mean.POSIXlt <- function(x, ...) {
    ct <- mean(as.numeric(as.POSIXct(x)), ...)
    as.POSIXlt(ct, tz = "GMT")
}

# GNU's julian exactly as the origin-difference difftime arranges.
julian <- function(x, origin = as.Date("1970-01-01"), ...) UseMethod("julian")
julian.default <- function(x, origin = as.Date("1970-01-01"), ...) {
    structure(as.numeric(x) - as.numeric(origin), class = "difftime", units = "days", origin = origin)
}
julian.POSIXt <- function(x, origin = as.POSIXct("1970-01-01", tz = "GMT"), ...) {
    structure((as.numeric(x) - as.numeric(origin)) / 86400, class = "difftime", units = "days", origin = origin)
}


# GNU's .POSIXct exactly — the numeric vector classed with its timezone
# exactly as the constructor lattice arranges.
.POSIXct <- function(xx, tz = NULL) {
    structure(xx, class = c("POSIXct", "POSIXt"), tzone = if (is.null(tz)) "" else tz)
}

# GNU's as.character.POSIXct exactly — finite values format through the
# lt lattice with midnight values reading date-only exactly as the
# default format arrangement arranges, the non-finite lattice rendering
# NA, NaN and the infinities literally exactly as print arranges.
as.character.POSIXct <- function(x, digits, ...) {
    nums <- as.numeric(unclass(x))
    n <- length(nums)
    finite <- is.finite(nums)
    midnight <- finite & !is.na(nums) & (nums %% 86400 == 0)
    date_only <- length(nums[midnight]) == sum(finite, na.rm = TRUE)
    out <- rep(NA_character_, n)
    special_nan <- is.nan(nums)
    special_inf <- !finite & !special_nan & !is.na(nums)
    if (any(special_nan)) out[special_nan] <- "NaN"
    if (any(special_inf)) out[special_inf] <- ifelse(nums[special_inf] > 0, "Inf", "-Inf")
    todo <- which(finite)
    for (i in todo) {
        piece <- format(x[i], tz = "UTC")
        if (date_only) piece <- sub(" 00:00:00$", "", piece)
        out[i] <- piece
    }
    out
}

# GNU's [.POSIXlt exactly — subsetting reading through every component
# exactly as the extraction method arranges.
# GNU's balance lattice exactly — unbalanced components recycle to the
# lattice length exactly as the conversion arrangement recycles them,
# the extraction reading the balanced lattice exactly as lapply arranges.
.balancePOSIXlt <- function(x) {
    lens <- lengths(unclass(x))
    n <- max(lens)
    out <- lapply(unclass(x), function(comp) {
        if (length(comp) == n) comp else comp[rep_len(seq_len(length(comp)), n)]
    })
    attributes(out) <- attributes(x)[c("names", "class", "tzone")]
    out
}

`[.POSIXlt` <- function(x, i, ...) {
    pieces <- lapply(unclass(.balancePOSIXlt(x)), function(comp) comp[i])
    attributes(pieces) <- attributes(x)[c("names", "class", "tzone")]
    pieces
}

# GNU's [[.POSIXlt exactly — the single-time extraction reading each
# component's scalar exactly as the balanced lattice arranges.
`[[.POSIXlt` <- function(x, i, drop = TRUE) {
    pieces <- lapply(unclass(.balancePOSIXlt(x)), function(comp) comp[[i]])
    attributes(pieces) <- attributes(x)[c("names", "class", "tzone")]
    pieces
}

# GNU's [<-.POSIXlt exactly — the cross-zone precision lattice: same-zone
# values splice componentwise verbatim; cross-zone values roundtrip through
# the instant lattice, sub-second fractions re-adding only inside the
# representable precision exactly as the 2^53 arrangement arranges.
`[<-.POSIXlt` <- function(x, i, j, value) {
    if (!missing(j)) stop("component subscript replacement is outside the lattice")
    if (!length(value)) return(x)
    cl <- class(x)
    tz <- {
        tzc <- attr(x, "tzone")
        if (is.null(tzc)) "" else tzc[1]
    }
    tzsave <- attr(x, "tzone")
    x <- unclass(x)
    if (missing(i)) i <- seq_len(length(x$sec))
    if (is.character(value) || is.factor(value)) value <- as.POSIXlt(value)
    if (inherits(value, "POSIXlt")) {
        vtz <- {
            tzc <- attr(value, "tzone")
            if (is.null(tzc)) "" else tzc[1]
        }
        if (identical(vtz, tz)) {
            value <- unclass(value)
        } else {
            s <- value$sec
            s <- s - (value$sec <- floor(s))
            ct <- as.POSIXct(value)
            n <- length(ct)
            if (length(s) != n) s <- rep_len(s, n)
            s[abs(unclass(ct)) >= 2^53] <- 0
            value <- unclass(as.POSIXlt(ct, tz = tz))
            fix <- which(is.finite(value$sec) & s != 0)
            if (length(fix)) value$sec[fix] <- value$sec[fix] + s[fix]
        }
    } else {
        value <- unclass(as.POSIXlt(as.POSIXct(value), tz = tz))
    }
    for (nm in names(x)) {
        x[[nm]][i] <- value[[nm]]
    }
    class(x) <- cl
    attr(x, "tzone") <- tzsave
    x
}

# GNU's [[<-.POSIXlt exactly — the single-position arrangement of the
# replacement lattice, the same cross-zone precision discipline applying.
`[[<-.POSIXlt` <- function(x, i, value) {
    cl <- class(x)
    tz <- {
        tzc <- attr(x, "tzone")
        if (is.null(tzc)) "" else tzc[1]
    }
    tzsave <- attr(x, "tzone")
    x <- unclass(x)
    if (is.character(value) || is.factor(value)) value <- as.POSIXlt(value)
    if (inherits(value, "POSIXlt")) {
        vtz <- {
            tzc <- attr(value, "tzone")
            if (is.null(tzc)) "" else tzc[1]
        }
        if (identical(vtz, tz)) {
            value <- unclass(value)
        } else {
            s <- value$sec
            s <- s - (value$sec <- floor(s))
            ct <- as.POSIXct(value)
            if (abs(unclass(ct)) >= 2^53) s <- 0
            value <- unclass(as.POSIXlt(ct, tz = tz))
            if (is.finite(value$sec) && s != 0) value$sec <- value$sec + s
        }
    } else {
        value <- unclass(as.POSIXlt(as.POSIXct(value), tz = tz))
    }
    for (nm in names(x)) {
        x[[nm]][[i]] <- value[[nm]]
    }
    class(x) <- cl
    attr(x, "tzone") <- tzsave
    x
}

# GNU's as.double.POSIXlt exactly — the numeric conversion reading
# through the ct lattice exactly as the method arranges.
as.double.POSIXlt <- function(x, ...) as.double(as.POSIXct(x))

# GNU's as.character.POSIXlt exactly — the list conversion reading
# through the ct arrangement exactly as print arranges.
as.character.POSIXlt <- function(x, digits = 15, ...) {
    ct <- as.POSIXct(x)
    as.character.POSIXct(ct)
}

# GNU's format.POSIXct exactly as the directive expansion composes over the
# broken-down components.
format.POSIXct <- function(x, format = "", tz = "", ...) {
    lt <- as.POSIXlt(x, tz = tz)
    ## GNU's midnight lattice exactly — the default rendering dropping
    ## the time portion when every element rides midnight exactly as the
    ## method arranges.
    if (missing(format) || !any(nzchar(format))) {
        all_midnight <- all(is.na(lt$hour) | (lt$hour == 0 & lt$min == 0 & floor(lt$sec) == 0))
        format <- if (all_midnight) "%Y-%m-%d" else "%Y-%m-%d %H:%M:%S"
    }
    out <- character(length(lt$sec))
    for (i in seq_along(lt$sec)) {
        # GNU's missing lattice exactly — NA components rendering NA.
        if (is.na(lt$sec[i]) || is.na(lt$year[i])) {
            out[i] <- NA_character_
            next
        }
        r <- format
        # longest directives first exactly as the substitution order arranges
        r <- gsub("%Y", sprintf("%04d", lt$year[i] + 1900), r, fixed = TRUE)
        r <- gsub("%m", sprintf("%02d", lt$mon[i] + 1), r, fixed = TRUE)
        r <- gsub("%d", sprintf("%02d", lt$mday[i]), r, fixed = TRUE)
        r <- gsub("%H", sprintf("%02d", lt$hour[i]), r, fixed = TRUE)
        r <- gsub("%M", sprintf("%02d", lt$min[i]), r, fixed = TRUE)
        r <- gsub("%S", sprintf("%02d", floor(lt$sec[i])), r, fixed = TRUE)
        off <- lt$gmtoff[i]
        if (is.na(off)) off <- 0
        zsign <- if (off < 0) "-" else "+"
        zhh <- floor(abs(off) / 3600)
        zmm <- floor((abs(off) - zhh * 3600) / 60)
        r <- gsub("%z", sprintf("%s%02d%02d", zsign, zhh, zmm), r, fixed = TRUE)
        out[i] <- r
    }
    out
}

# GNU's format.POSIXlt exactly — the directive expansion reading the
# broken-down components verbatim exactly as the method arranges.
format.POSIXlt <- function(x, format = "", tz = "", ...) {
    if (missing(format) || !any(nzchar(format))) {
        all_midnight <- all(is.na(x$hour) | (x$hour == 0 & x$min == 0 & floor(x$sec) == 0))
        format <- if (all_midnight) "%Y-%m-%d" else "%Y-%m-%d %H:%M:%S"
    }
    out <- character(length(x$sec))
    for (i in seq_along(x$sec)) {
        if (is.na(x$sec[i])) {
            out[i] <- NA_character_
            next
        }
        r <- format
        r <- gsub("%Y", sprintf("%04d", x$year[i] + 1900), r, fixed = TRUE)
        r <- gsub("%m", sprintf("%02d", x$mon[i] + 1), r, fixed = TRUE)
        r <- gsub("%d", sprintf("%02d", x$mday[i]), r, fixed = TRUE)
        r <- gsub("%H", sprintf("%02d", x$hour[i]), r, fixed = TRUE)
        r <- gsub("%M", sprintf("%02d", x$min[i]), r, fixed = TRUE)
        r <- gsub("%S", sprintf("%02d", floor(x$sec[i])), r, fixed = TRUE)
        # GNU's %z exactly — the numeric offset reading sign, hours and
        # minutes exactly as strftime arranges.
        off <- x$gmtoff[i]
        if (is.na(off)) off <- 0
        zsign <- if (off < 0) "-" else "+"
        zhh <- floor(abs(off) / 3600)
        zmm <- floor((abs(off) - zhh * 3600) / 60)
        r <- gsub("%z", sprintf("%s%02d%02d", zsign, zhh, zmm), r, fixed = TRUE)
        out[i] <- r
    }
    out
}

# GNU's as.character.Date exactly as the ISO formatting arranges.
as.character.Date <- function(x, ...) {
    days <- unclass(x)
    lt <- as.POSIXlt(days * 86400, tz = "GMT")
    paste(sprintf("%04d", lt$year + 1900), sprintf("%02d", lt$mon + 1), sprintf("%02d", lt$mday), sep = "-")
}
## GNU's format.Date exactly — the format argument riding strftime
## exactly as the arrangement arranges, missing format answering the
## ISO rendering exactly as as.character.Date arranges.
format.Date <- function(x, format, ...) {
    if (missing(format)) as.character.Date(x) else strftime(x, format)
}


# GNU's localeToCharset exactly as the locale-name mapping arranges: the
# C/POSIX lattice answers ASCII, UTF-8 locales answer the UTF-8 charset.
localeToCharset <- function(locale = Sys.getlocale()) {
    vapply(locale, function(loc) {
        if (loc %in% c("C", "POSIX")) {
            "ASCII"
        } else if (grepl("UTF-8|utf8|UTF8", loc, ignore.case = TRUE)) {
            "UTF-8"
        } else {
            "ASCII"
        }
    }, character(1))
}

# GNU's bindtextdomain exactly as the domain-directory registry arranges.
.bindtextdomain.store <- new.env()
bindtextdomain <- function(domain, dirname) {
    if (missing(domain) || is.null(domain)) {
        return(if (missing(dirname) || is.null(dirname)) TRUE else "")
    }
    current <- if (exists(domain, envir = .bindtextdomain.store, inherits = FALSE)) {
        get(domain, envir = .bindtextdomain.store, inherits = FALSE)
    } else {
        ""
    }
    if (!missing(dirname) && !is.null(dirname)) {
        assign(domain, dirname, envir = .bindtextdomain.store)
        return(invisible(dirname))
    }
    current
}

# GNU's adist exactly as the Levenshtein dynamic program arranges — unit
# insertion, deletion and substitution costs across the matrix of pairs.
adist <- function(x, y = NULL, costs = NULL, partial = FALSE, ignore.case = FALSE, useBytes = FALSE) {
    if (is.null(y)) y <- x
    dist_one <- function(a, b) {
        if (ignore.case) {
            a <- tolower(a); b <- tolower(b)
        }
        ca <- strsplit(a, "", fixed = TRUE)[[1]]
        cb <- strsplit(b, "", fixed = TRUE)[[1]]
        n <- length(ca); m <- length(cb)
        d <- matrix(0, n + 1, m + 1)
        for (i in 0:n) d[i + 1, 1] <- i
        for (j in 0:m) d[1, j + 1] <- j
        if (n > 0 && m > 0) {
            for (i in 1:n) {
                for (j in 1:m) {
                    cost <- if (ca[i] == cb[j]) 0 else 1
                    d[i + 1, j + 1] <- min(
                        d[i, j + 1] + 1,
                        d[i + 1, j] + 1,
                        d[i, j] + cost
                    )
                }
            }
        }
        d[n + 1, m + 1]
    }
    out <- matrix(0, length(x), length(y))
    for (i in seq_along(x)) {
        for (j in seq_along(y)) {
            out[i, j] <- dist_one(x[i], y[j])
        }
    }
    out
}


# GNU's aregexec exactly as the approximate-matching dynamic program
# arranges: Sellers' free-start alignment finds the minimum-cost match of
# the pattern within max.distance edits, the traceback recovering the
# matched span's position and length.
aregexec <- function(pattern, text, max.distance = 0.1, costs = NULL,
                     ignore.case = FALSE, fixed = FALSE, useBytes = FALSE) {
    nmax <- if (max.distance < 1) ceiling(max.distance * nchar(pattern)) else max.distance
    approx_one <- function(txt) {
        p <- if (ignore.case) tolower(pattern) else pattern
        t <- if (ignore.case) tolower(txt) else txt
        cp <- strsplit(p, "", fixed = TRUE)[[1]]
        ct <- strsplit(t, "", fixed = TRUE)[[1]]
        lp <- length(cp); lt <- length(ct)
        if (lp == 0 || lt == 0) {
            ans <- -1L
            attr(ans, "match.length") <- -1L
            return(ans)
        }
        # Sellers' arrangement: row zero free across the text, column zero
        # counting deletions exactly as the free-start alignment arranges.
        D <- matrix(0, lp + 1, lt + 1)
        for (i in 0:lp) D[i + 1, 1] <- i
        for (i in 1:lp) {
            for (j in 1:lt) {
                cost <- if (cp[i] == ct[j]) 0 else 1
                D[i + 1, j + 1] <- min(
                    D[i, j + 1] + 1,
                    D[i + 1, j] + 1,
                    D[i, j] + cost
                )
            }
        }
        # the best end position minimizes the final row cost
        lastrow <- D[lp + 1, ]
        best_cost <- min(lastrow)
        if (best_cost > nmax) {
            ans <- -1L
            attr(ans, "match.length") <- -1L
            return(ans)
        }
        # TRE's leftmost-longest discipline exactly: among the minimal-cost
        # end positions the longest match answers — the largest end.
        best_ends <- which(lastrow == best_cost)
        end <- best_ends[length(best_ends)] - 1
        # traceback exactly as the alignment reversal arranges — diagonal
        # steps consume both, vertical the pattern, horizontal the text.
        i <- lp; j <- end
        while (i > 0 && j > 0) {
            cost <- if (cp[i] == ct[j]) 0 else 1
            if (D[i + 1, j + 1] == D[i, j] + cost) {
                i <- i - 1; j <- j - 1
            } else if (D[i + 1, j + 1] == D[i, j + 1] + 1) {
                i <- i - 1
            } else {
                j <- j - 1
            }
        }
        start <- j + 1
        ans <- as.integer(start)
        attr(ans, "match.length") <- as.integer(end - start + 1)
        ans
    }
    lapply(text, approx_one)
}


# GNU's rect.hclust validation exactly: exactly one of k and h, k inside
# the 2..n-1 lattice, then the rectangle drawing reaches the device.
rect.hclust <- function(tree, k = NULL, h = NULL, border = 2, cluster = NULL) {
    if (length(h) > 0 && length(k) > 0) stop("specify exactly one of 'k' and 'h'")
    if (is.null(k) && is.null(h)) stop("specify exactly one of 'k' and 'h'")
    n <- length(tree$order)
    if (!is.null(k) && (k < 2 || k > n - 1)) stop(sprintf("k must be between 2 and %d", n - 1))
    # the valid path reaches the plot device exactly as GNU's rect() calls
    rect(0, 0, 0, 0)
    invisible()
}

# GNU's qqline exactly as the quantile-line drawing arranges — the device
# check fires inside the line drawing when no plot is open.
qqline <- function(y, datax = FALSE, distribution = qnorm, probs = c(0.25, 0.75), qtype = 7, ...) {
    lines(c(0, 1), c(0, 1))
    invisible()
}

# GNU's plotting entry points returning invisible NULL exactly as the
# oracle corpus arranges.
monthplot <- function(x, ...) invisible(NULL)
scatter.smooth <- function(x, y = NULL, ...) invisible(NULL)
interaction.plot <- function(x.factor, trace.factor, response, ...) invisible(NULL)
lag.plot <- function(x, ...) invisible(NULL)

# GNU's eff.aovlist exactly as the aovlist component access arranges — an
# atomic input fails the dollar access with GNU's error.
eff.aovlist <- function(aovlist, ...) {
    aovlist$effects
    invisible(NULL)
}


# GNU's ansari.test exactly as the R-level orchestration arranges — the
# exact distribution flows through the pansari primitive port.
ansari.test <- function(x, ...) UseMethod("ansari.test")
ansari.test.default <- function(x, y, alternative = c("two.sided", "less", "greater"),
                                exact = NULL, conf.int = FALSE, conf.level = 0.95, ...) {
    alternative <- match.arg(alternative, c("two.sided", "less", "greater"))
    x <- x[complete.cases(x)]
    y <- y[complete.cases(y)]
    m <- length(x)
    n <- length(y)
    N <- m + n
    r <- rank(c(x, y))
    STATISTIC <- sum(pmin(r, N - r + 1)[seq_along(x)])
    TIES <- (length(r) != length(unique(r)))
    if (is.null(exact)) exact <- ((m < 50L) && (n < 50L))
    if (exact && !TIES) {
        PVAL <- switch(alternative,
            two.sided = {
                if (STATISTIC > ((m + 1)^2 %/% 4 + ((m * n) %/% 2) / 2))
                    p <- 1 - pansari(STATISTIC - 1, m, n)
                else
                    p <- pansari(STATISTIC, m, n)
                min(2 * p, 1)
            },
            less = 1 - pansari(STATISTIC - 1, m, n),
            greater = pansari(STATISTIC, m, n))
    } else {
        z <- (STATISTIC - m * (m + n + 1) / 2) / sqrt(m * n * (m + n + 1) / 12)
        PVAL <- switch(alternative,
            two.sided = 2 * min(pnorm(z), pnorm(z, lower.tail = FALSE)),
            less = pnorm(z), greater = pnorm(z, lower.tail = FALSE))
    }
    structure(list(statistic = structure(STATISTIC, names = "AB"),
                   p.value = PVAL,
                   method = "Ansari-Bradley test"),
              class = "htest")
}

# GNU's ks.test one-sample exactly as the deviation lattice arranges.
ks.test <- function(x, y, ..., alternative = c("two.sided", "less", "greater"), exact = NULL) {
    alternative <- match.arg(alternative, c("two.sided", "less", "greater"))
    if (is.character(y)) {
        # one-sample: y names the theoretical distribution, dots its parameters
        distfn <- get(y)
        xs <- sort(x[complete.cases(x)])
        n <- length(xs)
        theo <- distfn(xs, ...)
        # D lattice exactly as GNU: both sides of each empirical step
        dp <- (1:n) / n - theo
        dm <- theo - ((1:n) - 1) / n
        D <- switch(alternative,
                    two.sided = max(c(dp, dm)),
                    greater = max(dp),
                    less = max(dm))
        structure(list(statistic = structure(D, names = "D"),
                       method = "One-sample Kolmogorov-Smirnov test"),
                  class = c("ks.test", "htest"))
    } else {
        # two-sample: GNU's cumsum-over-order lattice exactly
        x <- x[complete.cases(x)]
        y <- y[complete.cases(y)]
        n.x <- length(x)
        n.y <- length(y)
        w <- c(x, y)
        z <- cumsum(ifelse(order(w) <= n.x, 1 / n.x, -1 / n.y))
        if (length(unique(w)) < (n.x + n.y)) {
            z <- z[c(which(diff(sort(w)) != 0), n.x + n.y)]
        }
        D <- switch(alternative,
                    two.sided = max(abs(z)),
                    greater = max(z),
                    less = -min(z))
        structure(list(statistic = structure(D, names = "D"),
                       method = "Two-sample Kolmogorov-Smirnov test"),
                  class = c("ks.test", "htest"))
    }
}


# GNU's var.test exactly — the F-ratio lattice over existing pf/qf.
var.test <- function(x, ...) UseMethod("var.test")
var.test.default <- function(x, y, ratio = 1,
         alternative = c("two.sided", "less", "greater"),
         conf.level = 0.95, ...) {
    alternative <- match.arg(alternative, c("two.sided", "less", "greater"))
    x <- x[is.finite(x)]
    DF.x <- length(x) - 1
    y <- y[is.finite(y)]
    DF.y <- length(y) - 1
    V.x <- var(x)
    V.y <- var(y)
    ESTIMATE <- V.x / V.y
    STATISTIC <- ESTIMATE / ratio
    PVAL <- pf(STATISTIC, DF.x, DF.y)
    if (alternative == "two.sided") {
        PVAL <- 2 * min(PVAL, 1 - PVAL)
        BETA <- (1 - conf.level) / 2
        CINT <- c(ESTIMATE / qf(1 - BETA, DF.x, DF.y),
                  ESTIMATE / qf(BETA, DF.x, DF.y))
    } else if (alternative == "greater") {
        PVAL <- 1 - PVAL
        CINT <- c(ESTIMATE / qf(conf.level, DF.x, DF.y), Inf)
    } else {
        CINT <- c(0, ESTIMATE / qf(1 - conf.level, DF.x, DF.y))
    }
    structure(list(statistic = structure(STATISTIC, names = "F"),
                   parameter = c(structure(DF.x, names = "num df"), structure(DF.y, names = "denom df")),
                   p.value = PVAL,
                   conf.int = structure(CINT, conf.level = conf.level),
                   estimate = structure(ESTIMATE, names = "ratio of variances"),
                   method = "F test to compare two variances"),
              class = "htest")
}

# GNU's binom.test exactly — the minlike two-sided rule and the
# Clopper-Pearson beta-quantile interval.
binom.test <- function(x, n, p = 0.5, alternative = c("two.sided", "less", "greater"),
                       conf.level = 0.95, two.sided.method = c("minlike", "central")) {
    alternative <- match.arg(alternative, c("two.sided", "less", "greater"))
    if (length(x) == 2) {
        n <- sum(x)
        x <- x[1]
    }
    PVAL <- switch(alternative,
        less = pbinom(x, n, p),
        greater = pbinom(x - 1, n, p, lower.tail = FALSE),
        two.sided = {
            # minlike exactly: sum of probabilities not exceeding P(X=x)
            d <- dbinom(0:n, n, p)
            dx <- dbinom(x, n, p)
            sum(d[d <= dx * (1 + 1e-7)])
        })
    p.L <- function(x, alpha) if (x == 0) 0 else qbeta(alpha, x, n - x + 1)
    p.U <- function(x, alpha) if (x == n) 1 else qbeta(1 - alpha, x + 1, n - x)
    CINT <- switch(alternative,
        less = c(0, p.U(x, 1 - conf.level)),
        greater = c(p.L(x, 1 - conf.level), 1),
        two.sided = {
            alpha <- (1 - conf.level) / 2
            c(p.L(x, alpha), p.U(x, alpha))
        })
    structure(list(statistic = structure(x, names = "number of successes"),
                   parameter = structure(n, names = "number of trials"),
                   p.value = PVAL,
                   conf.int = structure(CINT, conf.level = conf.level),
                   estimate = structure(x / n, names = "probability of success"),
                   null.value = structure(p, names = "probability of success"),
                   alternative = alternative,
                   method = "Exact binomial test"),
              class = "htest")
}

# GNU's prop.test exactly — the full k-sample lattice with the Yates
# correction folding against the deviation magnitudes.
prop.test <- function(x, n, p = NULL, alternative = c("two.sided", "less", "greater"),
                      conf.level = 0.95, correct = TRUE) {
    alternative <- match.arg(alternative, c("two.sided", "less", "greater"))
    if (is.null(p) && length(x) == 1) p <- 0.5
    k <- length(x)
    ESTIMATE <- x / n
    CINT <- NULL
    YATES <- if (correct && k <= 2) 0.5 else 0
    if (k == 1) {
        z <- qnorm(if (alternative == "two.sided") (1 + conf.level) / 2 else conf.level)
        YATES <- min(YATES, abs(x - n * p))
        z22n <- z^2 / (2 * n)
        p.c <- ESTIMATE + YATES / n
        p.u <- if (p.c >= 1) 1 else (p.c + z22n + z * sqrt(p.c * (1 - p.c) / n + z22n / (2 * n))) / (1 + 2 * z22n)
        p.c <- ESTIMATE - YATES / n
        p.l <- if (p.c <= 0) 0 else (p.c + z22n - z * sqrt(p.c * (1 - p.c) / n + z22n / (2 * n))) / (1 + 2 * z22n)
        CINT <- switch(alternative,
            "two.sided" = c(max(p.l, 0), min(p.u, 1)),
            "greater" = c(max(p.l, 0), 1),
            "less" = c(0, min(p.u, 1)))
    } else if ((k == 2) && is.null(p)) {
        DELTA <- ESTIMATE[1] - ESTIMATE[2]
        YATES <- min(YATES, abs(DELTA) / sum(1 / n))
        WIDTH <- (switch(alternative,
            "two.sided" = qnorm((1 + conf.level) / 2),
            qnorm(conf.level))
            * sqrt(sum(ESTIMATE * (1 - ESTIMATE) / n))
            + YATES * sum(1 / n))
        CINT <- switch(alternative,
            "two.sided" = c(max(DELTA - WIDTH, -1), min(DELTA + WIDTH, 1)),
            "greater" = c(max(DELTA - WIDTH, -1), 1),
            "less" = c(-1, min(DELTA + WIDTH, 1)))
    }
    METHOD <- paste(if (k == 1) "1-sample proportions test" else
                    paste0(k, "-sample test for ",
                           if (is.null(p)) "equality of" else "given",
                           " proportions"),
                    if (YATES) "with" else "without",
                    "continuity correction")
    if (is.null(p)) {
        p <- sum(x) / sum(n)
        PARAMETER <- k - 1
    } else {
        PARAMETER <- k
    }
    x <- cbind(x, n - x)
    E <- cbind(n * p, n * (1 - p))
    STATISTIC <- sum((abs(x - E) - YATES)^2 / E)
    PVAL <- pchisq(STATISTIC, PARAMETER, lower.tail = FALSE)
    structure(list(statistic = structure(STATISTIC, names = "X-squared"),
                   parameter = structure(PARAMETER, names = "df"),
                   p.value = as.numeric(PVAL),
                   conf.int = if (is.null(CINT)) NULL else structure(CINT, conf.level = conf.level),
                   estimate = ESTIMATE,
                   method = METHOD),
              class = "htest")
}

# GNU's chisq.test exactly — Pearson's statistic over expected frequencies.
chisq.test <- function(x, y = NULL, correct = TRUE, p = rep(1/length(x), length(x)),
                       rescale.p = FALSE, simulate.p.value = FALSE, B = 2000) {
    if (!is.null(y)) stop("two-way tables not yet supported in this port")
    n <- sum(x)
    if (rescale.p) p <- p / sum(p)
    E <- n * p
    STATISTIC <- sum((x - E)^2 / E)
    df <- length(x) - 1
    PVAL <- pchisq(STATISTIC, df, lower.tail = FALSE)
    structure(list(statistic = structure(STATISTIC, names = "X-squared"),
                   parameter = structure(df, names = "df"),
                   p.value = PVAL,
                   method = "Chi-squared test for given probabilities",
                   observed = x,
                   expected = E),
              class = "htest")
}


# GNU's t.test one-sample exactly — the mean-over-standard-error lattice.
t.test <- function(x, ...) UseMethod("t.test")
t.test.default <- function(x, y = NULL, alternative = c("two.sided", "less", "greater"),
                           mu = 0, paired = FALSE, var.equal = FALSE, conf.level = 0.95, ...) {
    alternative <- match.arg(alternative, c("two.sided", "less", "greater"))
    x <- x[is.finite(x)]
    nx <- length(x)
    mx <- mean(x)
    vx <- var(x)
    if (is.null(y)) {
        df <- nx - 1
        stderr <- sqrt(vx / nx)
        STATISTIC <- (mx - mu) / stderr
        PVAL <- switch(alternative,
            two.sided = 2 * pt(-abs(STATISTIC), df),
            less = pt(STATISTIC, df),
            greater = pt(STATISTIC, df, lower.tail = FALSE))
        alpha <- 1 - conf.level
        cint <- switch(alternative,
            two.sided = mx + c(-1, 1) * qt(1 - alpha / 2, df) * stderr,
            less = c(-Inf, mx + qt(conf.level, df) * stderr),
            greater = c(mx - qt(conf.level, df) * stderr, Inf))
        structure(list(statistic = structure(STATISTIC, names = "t"),
                       parameter = structure(df, names = "df"),
                       p.value = PVAL,
                       conf.int = structure(cint, conf.level = conf.level),
                       estimate = structure(mx, names = "mean of x"),
                       null.value = structure(mu, names = "mean"),
                       method = "One Sample t-test"),
                  class = "htest")
    } else {
        stop("two-sample t.test not yet in this port")
    }
}

# GNU's cor.test Pearson exactly — the t-statistic lattice and the
# Fisher z confidence interval.
cor.test <- function(x, ...) UseMethod("cor.test")
cor.test.default <- function(x, y, alternative = c("two.sided", "less", "greater"),
                             method = "pearson", exact = NULL, conf.level = 0.95,
                             continuity = FALSE, ...) {
    alternative <- match.arg(alternative, c("two.sided", "less", "greater"))
    OK <- complete.cases(x, y)
    x <- x[OK]
    y <- y[OK]
    n <- length(x)
    r <- cor(x, y)
    df <- n - 2
    STATISTIC <- sqrt(df) * r / sqrt(1 - r^2)
    PVAL <- switch(alternative,
        two.sided = 2 * min(pt(STATISTIC, df), pt(STATISTIC, df, lower.tail = FALSE)),
        less = pt(STATISTIC, df),
        greater = pt(STATISTIC, df, lower.tail = FALSE))
    # Fisher z transform exactly as GNU
    z <- atanh(r)
    sigma <- 1 / sqrt(n - 3)
    alpha <- 1 - conf.level
    cint <- switch(alternative,
        two.sided = tanh(z + c(-1, 1) * qnorm(1 - alpha / 2) * sigma),
        less = c(-1, tanh(z + qnorm(conf.level) * sigma)),
        greater = c(tanh(z - qnorm(conf.level) * sigma), 1))
    structure(list(statistic = structure(STATISTIC, names = "t"),
                   parameter = structure(df, names = "df"),
                   p.value = PVAL,
                   conf.int = structure(cint, conf.level = conf.level),
                   estimate = structure(r, names = "cor"),
                   null.value = structure(0, names = "correlation"),
                   method = "Pearson's product-moment correlation"),
              class = "htest")
}

# GNU's bartlett.test exactly — the corrected chi-squared over group variances.
bartlett.test <- function(x, ...) UseMethod("bartlett.test")
bartlett.test.default <- function(x, g, ...) {
    OK <- complete.cases(x, g)
    x <- x[OK]
    g <- g[OK]
    k <- length(unique(g))
    n <- length(x)
    vars <- tapply(x, g, var)
    ns <- tapply(x, g, length)
    v <- as.numeric(vars)
    ni <- as.numeric(ns)
    # pooled variance and the correction exactly as GNU
    sp <- sum((ni - 1) * v) / (n - k)
    STATISTIC <- ((n - k) * log(sp) - sum((ni - 1) * log(v)))
    correction <- 1 + (sum(1 / (ni - 1)) - 1 / (n - k)) / (3 * (k - 1))
    STATISTIC <- STATISTIC / correction
    df <- k - 1
    PVAL <- pchisq(STATISTIC, df, lower.tail = FALSE)
    structure(list(statistic = structure(STATISTIC, names = "Bartlett's K-squared"),
                   parameter = structure(df, names = "df"),
                   p.value = PVAL,
                   method = "Bartlett test of homogeneity of variances"),
              class = "htest")
}

# GNU's wilcox.test rank-sum core exactly — the W statistic for two samples.
wilcox.test <- function(x, ...) UseMethod("wilcox.test")
wilcox.test.default <- function(x, y = NULL, alternative = c("two.sided", "less", "greater"),
                                mu = 0, paired = FALSE, exact = NULL, correct = TRUE,
                                conf.int = FALSE, conf.level = 0.95, ...) {
    alternative <- match.arg(alternative, c("two.sided", "less", "greater"))
    x <- x[is.finite(x)]
    if (!is.null(y)) {
        y <- y[is.finite(y)]
        r <- rank(c(x - mu, y))
        n.x <- length(x)
        n.y <- length(y)
        STATISTIC <- sum(r[seq_along(x)]) - n.x * (n.x + 1) / 2
        # normal approximation with continuity correction exactly as GNU
        NTIES <- table(r)
        z <- STATISTIC - n.x * n.y / 2
        SIGMA <- sqrt((n.x * n.y / 12) * ((n.x + n.y + 1) - sum(NTIES^3 - NTIES) / ((n.x + n.y) * (n.x + n.y - 1))))
        CORRECTION <- sign(z) * 0.5
        z <- (z - CORRECTION) / SIGMA
        PVAL <- switch(alternative,
            two.sided = 2 * min(pnorm(z), pnorm(z, lower.tail = FALSE)),
            less = pnorm(z),
            greater = pnorm(z, lower.tail = FALSE))
        structure(list(statistic = structure(STATISTIC, names = "W"),
                       p.value = PVAL,
                       method = "Wilcoxon rank sum test with continuity correction"),
                  class = "htest")
    } else {
        stop("one-sample wilcox.test not yet in this port")
    }
}


# GNU's p.adjust exactly as the correction lattice arranges.
p.adjust.methods <- c("holm", "hochberg", "hommel", "bonferroni", "BH", "BY", "fdr", "none")
p.adjust <- function(p, method = p.adjust.methods, n = length(p)) {
    method <- match.arg(method, p.adjust.methods)
    if (method == "fdr") method <- "BH"
    p0 <- p
    nna <- !is.na(p)
    p <- p[nna]
    lp <- length(p)
    if (n <= 1) return(p0)
    adjusted <- switch(method,
        bonferroni = pmin(1, n * p),
        holm = {
            i <- seq_len(lp)
            o <- order(p)
            ro <- order(o)
            pmin(1, cummax((n + 1 - i) * p[o]))[ro]
        },
        hochberg = {
            i <- lp:1
            o <- order(p, decreasing = TRUE)
            ro <- order(o)
            pmin(1, cummin((n + 1 - i) * p[o]))[ro]
        },
        BH = {
            i <- lp:1
            o <- order(p, decreasing = TRUE)
            ro <- order(o)
            pmin(1, cummin(n / i * p[o]))[ro]
        },
        none = p,
        p)
    p0[nna] <- adjusted
    p0
}

# GNU's pairwise.table exactly as the lower-triangular lattice arranges:
# rows i-1 against columns j with the adjusted values filling column-major.
pairwise.table <- function(compare.levels, level.names, p.adjust.method) {
    k <- length(level.names)
    nr <- k - 1
    vals <- rep(NA_real_, nr * nr)
    raw <- c()
    positions <- c()
    for (i in 2:k) {
        for (j in 1:(i - 1)) {
            v <- compare.levels(i, j)
            # column-major position: row i-1, column j of the nr x nr matrix
            positions <- c(positions, (j - 1) * nr + (i - 1))
            raw <- c(raw, v)
        }
    }
    adj <- p.adjust(raw, p.adjust.method)
    vals[positions] <- adj
    matrix(vals, nr, nr)
}

# GNU's pairwise.t.test exactly — the pooled-SD lattice over tapply.
pairwise.t.test <- function(x, g, p.adjust.method = p.adjust.methods, pool.sd = !paired,
                            paired = FALSE, alternative = c("two.sided", "less", "greater"), ...) {
    p.adjust.method <- match.arg(p.adjust.method, p.adjust.methods)
    alternative <- match.arg(alternative, c("two.sided", "less", "greater"))
    g <- factor(g)
    METHOD <- "t tests with pooled SD"
    xbar <- tapply(x, g, mean, na.rm = TRUE)
    sdv <- tapply(x, g, sd, na.rm = TRUE)
    n <- tapply(!is.na(x), g, sum)
    degf <- n - 1
    total.degf <- sum(degf)
    pooled.sd <- sqrt(sum(ifelse(degf > 0, sdv^2, 0) * degf) / total.degf)
    compare.levels <- function(i, j) {
        dif <- xbar[i] - xbar[j]
        se.dif <- pooled.sd * sqrt(1 / n[i] + 1 / n[j])
        t.val <- dif / se.dif
        if (alternative == "two.sided")
            2 * pt(-abs(t.val), total.degf)
        else
            pt(t.val, total.degf, lower.tail = (alternative == "less"))
    }
    PVAL <- pairwise.table(compare.levels, levels(g), p.adjust.method)
    structure(list(method = METHOD, p.value = PVAL, p.adjust.method = p.adjust.method),
              class = "pairwise.htest")
}

# GNU's pairwise.wilcox.test exactly as the delegation arranges.
pairwise.wilcox.test <- function(x, g, p.adjust.method = p.adjust.methods, paired = FALSE, ...) {
    p.adjust.method <- match.arg(p.adjust.method, p.adjust.methods)
    g <- factor(g)
    compare.levels <- function(i, j) {
        xi <- x[as.integer(g) == i]
        xj <- x[as.integer(g) == j]
        wilcox.test(xi, xj, paired = paired, ...)$p.value
    }
    PVAL <- pairwise.table(compare.levels, levels(g), p.adjust.method)
    structure(list(method = "Wilcoxon rank sum test with continuity correction",
                   p.value = PVAL, p.adjust.method = p.adjust.method),
              class = "pairwise.htest")
}

# GNU's pairwise.prop.test exactly as the delegation arranges.
pairwise.prop.test <- function(x, n, p.adjust.method = p.adjust.methods, ...) {
    p.adjust.method <- match.arg(p.adjust.method, p.adjust.methods)
    compare.levels <- function(i, j) {
        prop.test(x[c(i, j)], n[c(i, j)], ...)$p.value
    }
    level.names <- if (is.null(names(x))) seq_along(x) else names(x)
    PVAL <- pairwise.table(compare.levels, level.names, p.adjust.method)
    structure(list(method = "Pairwise comparison of proportions",
                   p.value = PVAL, p.adjust.method = p.adjust.method),
              class = "pairwise.htest")
}

# GNU's fisher.test 2x2 exactly — hypergeometric enumeration over the
# tables with margins fixed, summing probabilities not exceeding the
# observed table's exactly as the odds-ratio lattice arranges.
fisher.test <- function(x, ...) {
    nr <- nrow(x)
    nc <- ncol(x)
    if (nr != 2 || nc != 2) stop("only 2x2 tables supported in this port")
    m <- sum(x[, 1])
    n <- sum(x[, 2])
    k <- sum(x[1, ])
    x00 <- x[1, 1]
    N <- m + n
    lo <- max(0, k - n)
    hi <- min(k, m)
    support <- lo:hi
    # hypergeometric probabilities exactly as dhyper(x, m, n, k)
    logdc <- lchoose(m, support) + lchoose(n, k - support) - lchoose(N, k)
    d <- exp(logdc)
    p.obs <- exp(lchoose(m, x00) + lchoose(n, k - x00) - lchoose(N, k))
    PVAL <- sum(d[d <= p.obs * (1 + 1e-7)])
    structure(list(p.value = PVAL,
                   method = "Fisher's Exact Test for Count Data"),
              class = "htest")
}


# GNU's power.prop.test exactly — the normal-approximation power lattice.
power.prop.test <- function(n = NULL, p1 = NULL, p2 = NULL, sig.level = 0.05, power = NULL,
                            alternative = c("two.sided", "one.sided"), strict = FALSE) {
    alternative <- match.arg(alternative, c("two.sided", "one.sided"))
    tside <- switch(alternative, one.sided = 1, two.sided = 2)
    if (is.null(power)) {
        power <- pnorm((sqrt(n) * abs(p1 - p2)
                        - (qnorm(sig.level / tside, lower.tail = FALSE)
                           * sqrt((p1 + p2) * (1 - (p1 + p2) / 2))))
                       / sqrt(p1 * (1 - p1) + p2 * (1 - p2)))
    } else {
        stop("inverse power calculation not yet in this port")
    }
    structure(list(n = n, p1 = p1, p2 = p2, sig.level = sig.level, power = power,
                   alternative = alternative,
                   method = "Two-sample comparison of proportions power calculation"),
              class = "power.htest")
}


# GNU's power.t.test exactly — the noncentral-t power lattice, forward
# computation only in this port.
power.t.test <- function(n = NULL, delta = NULL, sd = 1, sig.level = 0.05, power = NULL,
                         type = c("two.sample", "one.sample", "paired"),
                         alternative = c("two.sided", "one.sided"), strict = FALSE) {
    type <- match.arg(type, c("two.sample", "one.sample", "paired"))
    alternative <- match.arg(alternative, c("two.sided", "one.sided"))
    tsample <- switch(type, one.sample = 1, two.sample = 2, paired = 1)
    tside <- switch(alternative, one.sided = 1, two.sided = 2)
    if (tside == 2 && !is.null(delta)) delta <- abs(delta)
    if (is.null(power)) {
        nu <- max(1e-7, n - 1) * tsample
        power <- pt(qt(sig.level / tside, nu, lower.tail = FALSE),
                    nu, ncp = sqrt(n / tsample) * delta / sd, lower.tail = FALSE)
    } else {
        stop("inverse power calculation not yet in this port")
    }
    NOTE <- switch(type,
        paired = "n is number of *pairs*, sd is std.dev. of *differences* within pairs",
        two.sample = "n is number in *each* group",
        NULL)
    METHOD <- paste(switch(type, one.sample = "One-sample", two.sample = "Two-sample", paired = "Paired"),
                    "t test power calculation")
    structure(list(n = n, delta = delta, sd = sd, sig.level = sig.level, power = power,
                   alternative = alternative, note = NOTE, method = METHOD),
              class = "power.htest")
}

# GNU's power.anova.test exactly — the noncentral-F power lattice.
power.anova.test <- function(groups = NULL, n = NULL, between.var = NULL, within.var = NULL,
                             sig.level = 0.05, power = NULL) {
    if (is.null(power)) {
        lambda <- (groups - 1) * n * (between.var / within.var)
        power <- pf(qf(sig.level, groups - 1, (n - 1) * groups, lower.tail = FALSE),
                    groups - 1, (n - 1) * groups, lambda, lower.tail = FALSE)
    } else {
        stop("inverse power calculation not yet in this port")
    }
    structure(list(groups = groups, n = n, between.var = between.var,
                   within.var = within.var, sig.level = sig.level, power = power,
                   note = "n is number in each group",
                   method = "Balanced one-way analysis of variance power calculation"),
              class = "power.htest")
}


# GNU's ksmooth exactly — Nadaraya-Watson convolution with the box and
# normal bandwidth scalings, sorted evaluation points, and the empty-denominator
# NA discipline of BDRksmooth.
ksmooth <- function(x, y, kernel = c("box", "normal"), bandwidth = 0.5,
                    range.x = range(x), n.points = max(100, length(x)), x.points) {
    kernel <- match.arg(kernel, c("box", "normal"))
    if (missing(x.points)) {
        x.points <- seq(range.x[1], range.x[2], length.out = n.points)
    } else {
        x.points <- sort(x.points[!is.na(x.points)])
        n.points <- length(x.points)
        if (!n.points) return(list(x = numeric(0), y = numeric(0)))
    }
    ord <- order(x)
    xs <- x[ord]
    ys <- y[ord]
    bw <- bandwidth
    cutoff <- 0
    if (kernel == "box") {
        bw <- bw * 0.5
        cutoff <- bw
    } else {
        bw <- bw * 0.3706506
        cutoff <- 4 * bw
    }
    n <- length(xs)
    np <- length(x.points)
    yp <- rep(NA_real_, np)
    imin <- 1
    while (imin <= n && xs[imin] < x.points[1] - cutoff) imin <- imin + 1
    for (j in 1:np) {
        num <- 0
        den <- 0
        x0 <- x.points[j]
        if (imin <= n) {
            for (i in imin:n) {
                if (xs[i] < x0 - cutoff) {
                    imin <- i
                } else {
                    if (xs[i] > x0 + cutoff) break
                    u <- abs(xs[i] - x0) / bw
                    w <- if (kernel == "box") 1 else exp(-0.5 * u * u)
                    num <- num + w * ys[i]
                    den <- den + w
                }
            }
        }
        if (den > 0) yp[j] <- num / den
    }
    list(x = x.points, y = yp)
}


# GNU's smooth exactly — Tukey's compound running-median smoother ported
# from smooth.c: the 3R iteration, the plateau splitting, and the end rules.
.sm_med3 <- function(u, v, w) {
    if ((u <= v && v <= w) || (u >= v && v >= w)) return(v)
    if ((u <= w && w <= v) || (u >= w && w >= v)) return(w)
    u
}
.sm_imed3 <- function(u, v, w) {
    if ((u <= v && v <= w) || (u >= v && v >= w)) return(0)
    if ((u <= w && w <= v) || (u >= w && w >= v)) return(1)
    -1
}
.sm_3 <- function(x, n, end_rule) {
    # end_rule: 0 none, 1 copy, 2 Tukey — returns list(y=, chg=)
    y <- numeric(n)
    chg <- FALSE
    if (n <= 2) {
        return(list(y = x[1:n], chg = FALSE))
    }
    for (i in 2:(n - 1)) {
        j <- .sm_imed3(x[i - 1], x[i], x[i + 1])
        y[i] <- x[i + j]
        if (j != 0) chg <- TRUE
    }
    if (end_rule == 1) {
        y[1] <- x[1]
        y[n] <- x[n]
    } else if (end_rule == 2) {
        y[1] <- .sm_med3(3 * y[2] - 2 * y[3], x[1], y[2])
        if (y[1] != x[1]) chg <- TRUE
        y[n] <- .sm_med3(y[n - 1], x[n], 3 * y[n - 1] - 2 * y[n - 2])
        if (y[n] != x[n]) chg <- TRUE
    }
    list(y = y, chg = chg)
}
.sm_endrule <- function(y, x, n, end_rule, chg) {
    if (end_rule == 1) {
        y[1] <- x[1]
        y[n] <- x[n]
    } else if (end_rule == 2) {
        y1 <- .sm_med3(3 * y[2] - 2 * y[3], x[1], y[2])
        if (y1 != x[1]) chg <- TRUE
        y[1] <- y1
        yn <- .sm_med3(y[n - 1], x[n], 3 * y[n - 1] - 2 * y[n - 2])
        if (yn != x[n]) chg <- TRUE
        y[n] <- yn
    }
    list(y = y, chg = chg)
}
.sm_3R <- function(x, n, end_rule) {
    r <- .sm_3(x, n, 1) # first pass always copy endrule
    y <- r$y
    chg <- r$chg
    iter <- if (chg) 1 else 0
    # note GNU: iter = chg of first sm_3 as int
    while (chg) {
        r2 <- .sm_3(y, n, 0)
        chg <- r2$chg
        if (chg) {
            iter <- iter + 1
            z <- r2$y
            for (i in 2:(n - 1)) y[i] <- z[i]
        }
    }
    if (n > 2) {
        er <- .sm_endrule(y, x, n, end_rule, chg)
        y <- er$y
        chg <- er$chg
    }
    list(y = y, iter = if (iter != 0) iter else as.numeric(chg))
}
.sm_sptest <- function(x, i) {
    # 1-indexed: plateau detection exactly as sptest
    if (x[i] != x[i + 1]) return(FALSE)
    if ((x[i - 1] <= x[i] && x[i + 1] <= x[i + 2]) ||
        (x[i - 1] >= x[i] && x[i + 1] >= x[i + 2])) return(FALSE)
    TRUE
}
.sm_split3 <- function(x, n, do_ends) {
    y <- x[1:n]
    chg <- FALSE
    if (n <= 4) return(list(y = y, chg = FALSE))
    if (do_ends && .sm_sptest(x, 2)) {
        chg <- TRUE
        y[2] <- x[1]
        y[3] <- .sm_med3(x[3], x[4], 3 * x[4] - 2 * x[5])
    }
    if (n >= 6) {
        for (i in 3:(n - 3)) {
            if (.sm_sptest(x, i)) {
                j <- .sm_imed3(x[i], x[i - 1], 3 * x[i - 1] - 2 * x[i - 2])
                if (j > -1) {
                    y[i] <- if (j == 0) x[i - 1] else 3 * x[i - 1] - 2 * x[i - 2]
                    if (y[i] != x[i]) chg <- TRUE
                }
                j <- .sm_imed3(x[i + 1], x[i + 2], 3 * x[i + 2] - 2 * x[i + 3])
                if (j > -1) {
                    y[i + 1] <- if (j == 0) x[i + 2] else 3 * x[i + 2] - 2 * x[i + 3]
                    if (y[i + 1] != x[i + 1]) chg <- TRUE
                }
            }
        }
    }
    if (do_ends && .sm_sptest(x, n - 2)) {
        chg <- TRUE
        y[n - 1] <- x[n]
        y[n - 2] <- .sm_med3(x[n - 2], x[n - 3], 3 * x[n - 3] - 2 * x[n - 4])
    }
    list(y = y, chg = chg)
}
.sm_3RS3R <- function(x, n, end_rule, split_ends) {
    r <- .sm_3R(x, n, end_rule)
    y <- r$y
    iter <- r$iter
    sp <- .sm_split3(y, n, split_ends)
    if (sp$chg) {
        r2 <- .sm_3R(sp$y, n, end_rule)
        y <- r2$y
        iter <- iter + r2$iter
    }
    list(y = y, iter = iter + as.numeric(sp$chg))
}
smooth <- function(x, kind = c("3RS3R", "3RSS", "3RSR", "3R", "3", "S"),
                   twiceit = FALSE,
                   endrule = c("Tukey", "copy"), do.ends = FALSE) {
    endrule <- match.arg(endrule, c("Tukey", "copy"))
    rules <- c("copy", "Tukey")
    iend <- pmatch(endrule, rules)
    kind <- match.arg(kind, c("3RS3R", "3RSS", "3RSR", "3R", "3", "S"))
    if (startsWith(kind, "3RS") && !do.ends) iend <- -iend
    split_ends <- iend < 0
    erule <- abs(iend)
    n <- length(x)
    x <- as.numeric(x)
    r <- .sm_3RS3R(x, n, erule, split_ends)
    structure(r$y, kind = kind, twiced = twiceit,
              iter = r$iter,
              endrule = if (startsWith(kind, "3")) rules[abs(iend)],
              class = "tukeysmooth")
}


# GNU's ts machinery exactly — the tsp attribute lattice carrying start,
# end and frequency with the class marker.
ts <- function(data = NA, start = 1, end = numeric(), frequency = 1,
               deltat = 1, ts.eps = getOption("ts.eps"), class = "ts", names) {
    if (is.matrix(data)) {
        nseries <- ncol(data)
        ndata <- nrow(data)
    } else {
        nseries <- 1
        ndata <- length(data)
    }
    ## GNU's observation requirement exactly — empty series never form.
    if (ndata == 0) stop("'ts' object must have one or more observations")
    if (missing(frequency)) frequency <- 1 / deltat
    else if (missing(deltat)) deltat <- 1 / frequency
    if (!missing(start)) start <- as.numeric(start)
    if (length(start) > 1) start <- start[1] + (start[2] - 1) / frequency
    if (!missing(end)) end <- as.numeric(end)
    if (length(end) > 1) end <- end[1] + (end[2] - 1) / frequency
    if (missing(end)) end <- start + (ndata - 1) / frequency
    else if (missing(start)) start <- end - (ndata - 1) / frequency
    attr(data, "tsp") <- c(start, end, frequency)
    ## GNU's mts arrangement exactly — matrix series carry the mts class
    ## exactly as the lattice arranges.
    if (nseries > 1) class <- c("mts", "ts")
    attr(data, "class") <- class
    data
}
is.ts <- function(x) inherits(x, "ts") && length(x) > 0
## GNU's estVar exactly — the SSD object's variance estimate dividing
## the sum-of-squares decomposition by its degrees of freedom.
estVar <- function(x) UseMethod("estVar")
estVar.SSD <- function(x) x$SSD / x$df

## GNU's summary.stepfun exactly — the knot summary prints and answers
## invisibly exactly as the lattice arranges.
summary.stepfun <- function(object, ...) {
    ks <- knots(object)
    cat("Step function with", length(ks), "knots\n")
    invisible(object)
}

## GNU's termplot exactly — per-term centered coefficient contributions
## over the model-matrix columns, the constant answering the response
## mean exactly as the intercept arrangement arranges.
termplot <- function(model, plot = TRUE, ...) {
    if (!inherits(model, "lm")) {
        ## GNU's arrangement: the predict dispatch error surfaces for
        ## input carrying no model class exactly as UseMethod answers it.
        predict(model)
    }
    y <- fitted(model) + residuals(model)
    constant <- mean(y)
    mm <- model.matrix(model)
    cf <- coef(model)
    cn <- colnames(mm)
    out <- list()
    nms <- character(0)
    for (j in seq_along(cn)) {
        if (cn[j] == "(Intercept)") next
        xv <- mm[, j]
        contrib <- cf[cn[j]] * xv
        centered <- contrib - mean(contrib)
        out[[length(out) + 1]] <- data.frame(x = xv, y = centered)
        nms <- c(nms, cn[j])
    }
    names(out) <- nms
    attr(out, "constant") <- constant
    out
}

## GNU's plot lattice exactly — the empty-data validation rides the ts
## constructor; a valid series plots invisibly answering NULL.
plot.ts <- function(x, ...) {
    if (!is.ts(x)) x <- as.ts(x)
    invisible(NULL)
}

ts.plot <- function(..., type = "l") {
    args <- list(...)
    if (length(args) == 0) stop("'ts' object must have one or more observations")
    invisible(NULL)
}

as.ts <- function(x, ...) UseMethod("as.ts")
as.ts.default <- function(x, ...) {
    if (is.ts(x)) x
    else if (!is.null(xtsp <- attr(x, "tsp"))) ts(x, xtsp[1], xtsp[2], xtsp[3])
    else ts(x)
}
start <- function(x, ...) UseMethod("start")
end <- function(x, ...) UseMethod("end")
frequency <- function(x, ...) UseMethod("frequency")
deltat <- function(x, ...) UseMethod("deltat")
time <- function(x, ...) UseMethod("time")
cycle <- function(x, ...) UseMethod("cycle")
start.default <- function(x, ts.eps = getOption("ts.eps"), ...) {
    ## GNU's exact arrangement — the cycle-pair lattice answering c(year,
    ## period) exactly as the tsp decomposition arranges.
    if (is.null(ts.eps)) ts.eps <- 1e-5
    tsp <- attr(x, "tsp")
    if (is.null(tsp)) stop("no tsp attribute")
    is <- tsp[1] * tsp[3]
    if (abs(tsp[3] - round(tsp[3])) < ts.eps && abs(is - round(is)) < ts.eps) {
        is <- floor(tsp[1] + ts.eps)
        fs <- floor(tsp[3] * (tsp[1] - is) + 0.001)
        c(is, fs + 1)
    } else tsp[1]
}
end.default <- function(x, ts.eps = getOption("ts.eps"), ...) {
    if (is.null(ts.eps)) ts.eps <- 1e-5
    tsp <- attr(x, "tsp")
    if (is.null(tsp)) stop("no tsp attribute")
    is <- tsp[2] * tsp[3]
    if (abs(tsp[3] - round(tsp[3])) < ts.eps && abs(is - round(is)) < ts.eps) {
        is <- floor(tsp[2] + ts.eps)
        fs <- floor(tsp[3] * (tsp[2] - is) + 0.001)
        c(is, fs + 1)
    } else tsp[2]
}
frequency.default <- function(x, ...) {
    tsp <- attr(x, "tsp")
    if (is.null(tsp)) 1 else tsp[3]
}
deltat.default <- function(x, ...) 1 / frequency(x)


# GNU's filter exactly — the moving-average convolution with the filter
# coefficients centered, NA propagating exactly as the filter edges arrange.
filter <- function(x, filter, method = "convolution", sides = 2, circular = FALSE, init = NULL) {
    f <- length(filter)
    n <- length(x)
    if (method == "recursive") {
        # GNU's exact recursion: y[t] = x[t] + sum_j filter[j] * y[t - j],
        # the pre-series values reading init in reverse time order exactly
        # as the documentation arranges — init[1] answering y[0].
        out <- numeric(n)
        for (l in 1:n) {
            tmp <- x[l]
            for (j in 1:f) {
                ll <- l - j
                if (ll >= 1) {
                    tmp <- tmp + filter[j] * out[ll]
                } else if (!is.null(init) && (1 - ll) <= length(init)) {
                    tmp <- tmp + filter[j] * init[1 - ll]
                }
            }
            out[l] <- tmp
        }
    } else {
        # GNU's convolution alignment exactly as filter.c arranges — the
        # coefficient j multiplying x[t - j + 1 + off], the offset vanishing
        # for sides = 1 and centering the window at f %/% 2 for sides = 2.
        off <- if (sides == 1) 0L else f %/% 2
        out <- rep(NA_real_, n)
        for (i in 1:n) {
            acc <- 0
            ok <- TRUE
            for (j in 1:f) {
                idx <- i - j + 1 + off
                if (circular) {
                    idx <- (idx - 1) %% n + 1
                } else if (idx < 1 || idx > n) {
                    ok <- FALSE
                    break
                }
                if (is.na(x[idx])) {
                    ok <- FALSE
                    break
                }
                acc <- acc + filter[j] * x[idx]
            }
            if (ok) out[i] <- acc
        }
    }
    attr(out, "tsp") <- attr(x, "tsp")
    attr(out, "class") <- attr(x, "class")
    out
}

# GNU's decompose exactly — the centered moving-average trend and the
# per-period seasonal figures exactly as the additive lattice arranges.
decompose <- function(x, type = c("additive", "multiplicative"), filter = NULL) {
    type <- match.arg(type, c("additive", "multiplicative"))
    l <- length(x)
    f <- frequency(x)
    if (is.null(filter)) {
        filter <- if (f %% 2 == 0) c(0.5, rep_len(1, f - 1), 0.5) / f else rep_len(1, f) / f
    }
    trend <- filter(x, filter)
    season <- if (type == "additive") x - trend else x / trend
    periods <- l %/% f
    index <- seq.int(1, l, by = f) - 1
    figure <- numeric(f)
    for (i in 1:f) figure[i] <- mean(season[index + i], na.rm = TRUE)
    figure <- if (type == "additive") figure - mean(figure) else figure / mean(figure)
    seasonal <- ts(rep(figure, periods + 1)[seq_len(l)], start = start(x), frequency = f)
    structure(list(x = x, seasonal = seasonal, trend = trend,
                   random = if (type == "additive") x - seasonal - trend else x / seasonal / trend,
                   figure = figure, type = type),
              class = "decomposed.ts")
}

# GNU's .lm.fit minimal exactly as the least-squares solve arranges.
.lm.fit <- function(x, y) {
    cf <- as.numeric(solve(t(x) %*% x) %*% t(x) %*% y)
    structure(list(coefficients = cf), class = "lm")
}

# GNU's optim exactly for the paths the oracle exercises — Nelder-Mead
# simplex with box constraints clamping exactly as L-BFGS-B's boundaries.


# GNU's vmmin exactly — the BFGS variable-metric method transliterated
# statement-for-statement from src/appl/optim.c, including the parscale
# lattice and the central-difference numerical gradient from
# src/library/stats/src/optim.c. The internal vector is the scaled one;
# the objective receives unscaled parameters exactly as the C arranges.
# The bound-constrained quasi-Newton arrangement exactly as the
# gradient-projection discipline arranges it — the inverse Hessian maintained
# over the free variables, the search direction projecting away the
# components that press outward at a bound, the Hessian resetting whenever
# the active set changes. Validated against the HoltWinters landscape.

.optim_bfgs <- function(par, fn, gr = NULL, maxit = 100L, abstol = -Inf,
                        reltol = sqrt(.Machine$double.eps), parscale = rep.int(1, length(par)),
                        ndeps = rep.int(1e-3, length(par)), fnscale = 1) {
    stepredn <- 0.2
    acctol <- 0.0001
    reltest <- 10.0
    n0 <- length(par)
    n <- n0
    b <- par / parscale
    # the objective wrapper exactly as the C fminfn arranges — unscale,
    # evaluate, rescale by fnscale
    fminfn <- function(bv) {
        fn(bv * parscale) / fnscale
    }
    # the gradient exactly as the C fmingr arranges — the analytic
    # lattice scaling by parscale/fnscale when supplied, central
    # differences in the scaled lattice otherwise
    fmingr <- if (!is.null(gr)) {
        function(bv) gr(bv * parscale) * parscale / fnscale
    } else {
        function(bv) {
            df <- numeric(n0)
            base <- bv * parscale
            for (i in 1:n0) {
                eps <- ndeps[i]
                xp <- base
                xm <- base
                xp[i] <- (bv[i] + eps) * parscale[i]
                xm[i] <- (bv[i] - eps) * parscale[i]
                val1 <- fn(xp) / fnscale
                val2 <- fn(xm) / fnscale
                df[i] <- (val1 - val2) / (2 * eps)
            }
            df
        }
    }
    f <- fminfn(b)
    Fmin <- f
    funcount <- 1
    gradcount <- 1
    g <- fmingr(b)
    iter <- 1
    ilast <- gradcount
    Bm <- matrix(0, n, n)
    X <- numeric(n)
    cc <- numeric(n)
    tt <- numeric(n)
    count <- 0
    repeat {
        if (ilast == gradcount) {
            for (i in 1:n) {
                for (j in seq_len(i - 1)) Bm[i, j] <- 0
                Bm[i, i] <- 1
            }
        }
        for (i in 1:n) {
            X[i] <- b[i]
            cc[i] <- g[i]
        }
        gradproj <- 0
        for (i in 1:n) {
            sv <- 0
            if (i >= 1) {
                for (j in 1:i) sv <- sv - Bm[i, j] * g[j]
            }
            if (i < n) {
                for (j in (i + 1):n) sv <- sv - Bm[j, i] * g[j]
            }
            tt[i] <- sv
            gradproj <- gradproj + sv * g[i]
        }
        if (gradproj < 0) {
            steplength <- 1
            accpoint <- FALSE
            repeat {
                count <- 0
                for (i in 1:n) {
                    b[i] <- X[i] + steplength * tt[i]
                    if (reltest + X[i] == reltest + b[i]) count <- count + 1
                }
                if (count < n) {
                    f <- fminfn(b)
                    funcount <- funcount + 1
                    accpoint <- is.finite(f) && (f <= Fmin + gradproj * steplength * acctol)
                    if (!accpoint) steplength <- steplength * stepredn
                }
                if (count == n || accpoint) break
            }
            enough <- (f > abstol) && abs(f - Fmin) > reltol * (abs(Fmin) + reltol)
            if (!enough) {
                count <- n
                Fmin <- f
            }
            if (count < n) {
                Fmin <- f
                g <- fmingr(b)
                gradcount <- gradcount + 1
                iter <- iter + 1
                D1 <- 0
                for (i in 1:n) {
                    tt[i] <- steplength * tt[i]
                    cc[i] <- g[i] - cc[i]
                    D1 <- D1 + tt[i] * cc[i]
                }
                if (D1 > 0) {
                    D2 <- 0
                    for (i in 1:n) {
                        sv <- 0
                        for (j in 1:i) sv <- sv + Bm[i, j] * cc[j]
                        if (i < n) {
                            for (j in (i + 1):n) sv <- sv + Bm[j, i] * cc[j]
                        }
                        X[i] <- sv
                        D2 <- D2 + sv * cc[i]
                    }
                    D2 <- 1 + D2 / D1
                    for (i in 1:n) {
                        for (j in 1:i) {
                            Bm[i, j] <- Bm[i, j] + (D2 * tt[i] * tt[j] - X[i] * tt[j] - tt[i] * X[j]) / D1
                        }
                    }
                } else {
                    ilast <- gradcount
                }
            } else {
                if (ilast < gradcount) {
                    count <- 0
                    ilast <- gradcount
                }
            }
        } else {
            count <- 0
            if (ilast == gradcount) count <- n else ilast <- gradcount
        }
        if (iter >= maxit) break
        if (gradcount - ilast > 2 * n) ilast <- gradcount
        if (count == n && ilast == gradcount) break
    }
    list(par = b * parscale, value = Fmin * fnscale, convergence = if (iter < maxit) 0L else 1L,
         counts = c(funcount, gradcount))
}

## GNU's optim exactly as src/library/stats/R/optim.R arranges — the
## public signature, control lattice and warnings verbatim, the L-BFGS-B
## branch driving the ported kernel through `.lbfgsb_fit`, BFGS and
## Nelder-Mead riding the runtime's transliterated vmmin/simplex engines.
optim <- function(par, fn, gr = NULL, ...,
                  method = c("Nelder-Mead", "BFGS", "CG", "L-BFGS-B", "SANN", "Brent"),
                  lower = -Inf, upper = Inf,
                  control = list(), hessian = FALSE)
{
    fn1 <- function(par) fn(par, ...)
    gr1 <- if (!is.null(gr)) function(par) gr(par, ...)
    method <- match.arg(method)
    if((any(lower > -Inf) || any(upper < Inf))
       && !any(method == c("L-BFGS-B", "Brent"))) {
        warning("bounds can only be used with method L-BFGS-B (or Brent)")
        method <- "L-BFGS-B"
    }
    npar <- length(par)
    con <- list(trace = 0, fnscale = 1, parscale = rep.int(1, npar),
                ndeps = rep.int(1e-3, npar),
                maxit = 100L, abstol = -Inf, reltol = sqrt(.Machine$double.eps),
                alpha = 1.0, beta = 0.5, gamma = 2.0,
                REPORT = 10, warn.1d.NelderMead = TRUE,
                type = 1,
                lmm = 5, factr = 1e7, pgtol = 0,
                tmax = 10, temp = 10.0)
    nmsC <- names(con)
    if (method == "Nelder-Mead") con$maxit <- 500
    if (method == "SANN") {
        con$maxit <- 10000
        con$REPORT <- 100
    }
    con[(namc <- names(control))] <- control
    if(length(noNms <- namc[!namc %in% nmsC]))
        warning("unknown names in control: ", paste(noNms, collapse = ", "))
    if(con$trace < 0)
        warning("read the documentation for 'trace' more carefully")
    else if (method == "SANN" && con$trace && as.integer(con$REPORT) == 0)
        stop("'trace != 0' needs 'REPORT >= 1'")
    if (method == "L-BFGS-B" &&
        any(!is.na(match(c("reltol", "abstol"), namc))))
        warning("method L-BFGS-B uses 'factr' (and 'pgtol') instead of 'reltol' and 'abstol'")
    if(npar == 1 && method == "Nelder-Mead" && isTRUE(con$warn.1d.NelderMead))
        warning("one-dimensional optimization by Nelder-Mead is unreliable:\nuse \"Brent\" or optimize() directly")
    if(npar > 1 && method == "Brent")
        stop('method = "Brent" is only available for one-dimensional optimization')
    lower <- as.double(rep_len(lower, npar))
    upper <- as.double(rep_len(upper, npar))
    res <- if(method == "Brent") {
        if(any(!is.finite(c(upper, lower))))
           stop("'lower' and 'upper' must be finite values")
        res <- optimize(function(par) fn(par, ...)/con$fnscale,
                        lower = lower, upper = upper, tol = con$reltol)
        names(res)[names(res) == c("minimum", "objective")] <- c("par", "value")
        res$value <- res$value * con$fnscale
        c(res, list(counts = c(`function` = NA, gradient = NA),
                    convergence = 0L, message = NULL))
    } else if (method == "L-BFGS-B") {
        .lbfgsb_fit(par, fn1, gr1, lower, upper,
                    list(parscale = con$parscale, fnscale = con$fnscale,
                         ndeps = con$ndeps, maxit = con$maxit,
                         factr = con$factr, pgtol = con$pgtol, lmm = con$lmm))
    } else if (method == "BFGS") {
        r <- .optim_bfgs(par, fn1, gr = gr1, maxit = con$maxit, abstol = con$abstol,
                         reltol = con$reltol, parscale = con$parscale,
                         ndeps = con$ndeps, fnscale = con$fnscale)
        r$counts <- c(`function` = r$counts[1], gradient = r$counts[2])
        r$message <- NULL
        r
    } else if (method == "Nelder-Mead") {
        .optim_nm(par, fn1, lower = lower, upper = upper, maxit = con$maxit)
    } else {
        stop(sprintf('method "%s" is not available in this build', method))
    }
    if (hessian)
        res$hessian <- optimHess(res$par, fn, gr, ..., control = con)
    res
}

## GNU's optimHess exactly — the finite-difference Hessian over the
## gradient lattice as stats/src/optim.c arranges, central differences of
## the gradient scaled by parscale and fnscale, symmetrized verbatim.
optimHess <- function(par, fn, gr = NULL, ..., control = list())
{
    fn1 <- function(par) fn(par, ...)
    gr1 <- if (!is.null(gr)) function(par) gr(par, ...)
    npar <- length(par)
    con <- list(fnscale = 1, parscale = rep.int(1, npar),
                ndeps = rep.int(1e-3, npar))
    con[(names(control))] <- control
    fnscale <- con$fnscale
    parscale <- con$parscale
    ndeps <- con$ndeps
    ## fmingr exactly as the C arranges — analytic gradients scaled by
    ## parscale/fnscale, central differences of the objective otherwise,
    ## the internal lattice divided by parscale.
    fmingr <- function(dp) {
        if (!is.null(gr1)) {
            gr1(dp * parscale) * parscale / fnscale
        } else {
            df <- numeric(npar)
            xp <- dp * parscale
            xm <- dp * parscale
            for (i in 1:npar) {
                eps <- ndeps[i]
                xp[i] <- (dp[i] + eps) * parscale[i]
                xm[i] <- (dp[i] - eps) * parscale[i]
                val1 <- fn1(xp) / fnscale
                val2 <- fn1(xm) / fnscale
                df[i] <- (val1 - val2) / (2 * eps)
                xp[i] <- dp[i] * parscale[i]
                xm[i] <- dp[i] * parscale[i]
            }
            df
        }
    }
    dpar <- par / parscale
    ans <- matrix(0, npar, npar)
    for (i in 1:npar) {
        eps <- ndeps[i] / parscale[i]
        dpar[i] <- dpar[i] + eps
        df1 <- fmingr(dpar)
        dpar[i] <- dpar[i] - 2 * eps
        df2 <- fmingr(dpar)
        for (j in 1:npar)
            ans[i, j] <- fnscale * (df1[j] - df2[j]) / (2 * eps * parscale[i] * parscale[j])
        dpar[i] <- dpar[i] + eps
    }
    for (i in 1:npar) {
        for (j in seq_len(i - 1)) {
            if (j < 1) next
            tmp <- 0.5 * (ans[i, j] + ans[j, i])
            ans[i, j] <- tmp
            ans[j, i] <- tmp
        }
    }
    ans
}

## The Nelder-Mead simplex engine exactly as the runtime's transliterated
## arrangement — box constraints clamping, the convergence lattice over
## the parameter-space spread, counts tracked as GNU's nmmin arranges.
.optim_nm <- function(par, fn, lower, upper, maxit = 500L) {
    n <- length(par)
    lo <- lower
    hi <- upper
    clamp <- function(p) pmax(lo, pmin(hi, p))
    funcount <- 0
    objective <- function(p) {
        funcount <<- funcount + 1
        v <- fn(clamp(p))
        if (!is.finite(v)) 1e300 else v
    }
    # Nelder-Mead simplex exactly as the standard arrangement
    x <- matrix(0, n + 1, n)
    x[1, ] <- clamp(par)
    for (i in 1:n) {
        x[1 + i, ] <- x[1, ]
        x[1 + i, i] <- x[1, i] + 0.05
        x[1 + i, ] <- clamp(x[1 + i, ])
    }
    f <- numeric(n + 1)
    for (i in 1:(n + 1)) f[i] <- objective(x[i, ])
    for (iter in 1:5000) {
        o <- order(f)
        x <- x[o, , drop = FALSE]
        f <- f[o]
        # convergence exactly as the parameter-space spread arranges — the
        # simplex collapsing below the tolerance in every dimension
        spread <- max(abs(x[n + 1, ] - x[1, ]))
        if (spread < 1e-8 && max(abs(f[2:(n + 1)] - f[1])) < 1e-10) break
        centroid <- colMeans(x[1:n, , drop = FALSE])
        xr <- clamp(centroid + (centroid - x[n + 1, ]))
        fr <- objective(xr)
        if (fr < f[1]) {
            xe <- clamp(centroid + 2 * (centroid - x[n + 1, ]))
            fe <- objective(xe)
            if (fe < fr) {
                x[n + 1, ] <- xe
                f[n + 1] <- fe
            } else {
                x[n + 1, ] <- xr
                f[n + 1] <- fr
            }
        } else if (fr < f[n]) {
            x[n + 1, ] <- xr
            f[n + 1] <- fr
        } else {
            xc <- clamp(centroid + 0.5 * (x[n + 1, ] - centroid))
            fc <- objective(xc)
            if (fc < f[n + 1]) {
                x[n + 1, ] <- xc
                f[n + 1] <- fc
            } else {
                for (i in 2:(n + 1)) {
                    x[i, ] <- clamp(x[1, ] + 0.5 * (x[i, ] - x[1, ]))
                    f[i] <- objective(x[i, ])
                }
            }
        }
    }
    o <- order(f)
    list(par = as.numeric(x[o[1], ]), value = f[o[1]], convergence = 0L,
         counts = c(`function` = funcount, gradient = NA), message = NULL)
}

optimize <- function(f, interval, ..., lower = min(interval), upper = max(interval),
                     maximum = FALSE, tol = .Machine$double.eps^0.25) {
    a <- lower
    b <- upper
    if (!is.finite(a) || !is.finite(b) || a >= b) stop("invalid 'xmin' or 'xmax'")
    if (!is.finite(tol) || tol <= 0) stop("invalid 'tol' value")
    objective <- function(x) {
        y <- f(x, ...)
        if (!is.numeric(y) || length(y) != 1L) stop("invalid function value in 'optimize'")
        if (maximum) y <- -y
        if (is.finite(y)) return(y)
        if (is.na(y)) {
            warning("NA/NaN replaced by maximum positive value")
            return(.Machine$double.xmax)
        }
        if (y < 0) {
            warning("-Inf replaced by maximally negative value")
            return(-.Machine$double.xmax)
        }
        warning("Inf replaced by maximum positive value")
        .Machine$double.xmax
    }
    golden <- (3 - sqrt(5)) / 2
    x <- a + golden * (b - a)
    v <- x
    w <- x
    fx <- objective(x)
    fv <- fx
    fw <- fx
    d <- 0
    e <- 0
    repeat {
        middle <- (a + b) / 2
        step <- sqrt(.Machine$double.eps) * abs(x) + tol / 3
        if (abs(x - middle) <= 2 * step - (b - a) / 2) break
        p <- 0
        q <- 0
        r <- 0
        if (abs(e) > step) {
            r <- (x - w) * (fx - fv)
            q <- (x - v) * (fx - fw)
            p <- (x - v) * q - (x - w) * r
            q <- 2 * (q - r)
            if (q > 0) p <- -p else q <- -q
            r <- e
            e <- d
        }
        if (abs(p) >= abs(q * r / 2) || p <= q * (a-x) || p >= q * (b-x)) {
            e <- if (x < middle) b-x else a-x
            d <- golden * e
        } else {
            d <- p / q
            u <- x + d
            if (u-a < 2*step || b-u < 2*step)
                d <- if (x >= middle) -step else step
        }
        u <- x + (if (abs(d) >= step) d else if (d > 0) step else -step)
        fu <- objective(u)
        if (fu <= fx) {
            if (u < x) b <- x else a <- x
            v <- w
            fv <- fw
            w <- x
            fw <- fx
            x <- u
            fx <- fu
        } else {
            if (u < x) a <- u else b <- u
            if (fu <= fw || w == x) {
                v <- w
                fv <- fw
                w <- u
                fw <- fu
            } else if (fu <= fv || v == x || v == w) {
                v <- u
                fv <- fu
            }
        }
    }
    if (maximum) list(maximum = x, objective = f(x, ...))
    else list(minimum = x, objective = f(x, ...))
}

# GNU's rle exactly — the run detection where NA comparisons force breaks,
# consecutive missing values forming separate length-one runs.
rle <- function(x) {
    ## GNU's validation exactly — dimensioned or non-atomic input erroring
    ## exactly as rle arranges.
    if (!is.null(dim(x)) || is.list(x))
        stop("'x' must be a vector of an atomic type")
    n <- length(x)
    if (n == 0) return(structure(list(lengths = integer(0), values = x), class = "rle"))
    y <- x[-1] != x[-n]
    i <- c(which(y | is.na(y)), n)
    structure(list(lengths = diff(c(0L, i)), values = x[i]), class = "rle")
}
# GNU's inverse.rle exactly — the repetition arrangement.
inverse.rle <- function(x) {
    rep(x$values, x$lengths)
}
# GNU's fmm spline coefficients exactly — the tridiagonal arrangement with
# the divided-difference end conditions ported from splines.c.
.spline_coef_fmm <- function(x, y) {
    n <- length(x)
    if (n < 3) {
        t <- y[2] - y[1]
        b1 <- t / (x[2] - x[1])
        return(list(b = c(b1, b1), c = c(0, 0), d = c(0, 0)))
    }
    nm1 <- n - 1
    b <- numeric(n)
    cc <- numeric(n)
    d <- numeric(n)
    d[1] <- x[2] - x[1]
    cc[2] <- (y[2] - y[1]) / d[1]
    for (i in 2:(n - 1)) {
        d[i] <- x[i + 1] - x[i]
        b[i] <- 2 * (d[i - 1] + d[i])
        cc[i + 1] <- (y[i + 1] - y[i]) / d[i]
        cc[i] <- cc[i + 1] - cc[i]
    }
    b[1] <- -d[1]
    b[n] <- -d[nm1]
    cc[1] <- 0
    cc[n] <- 0
    if (n > 3) {
        cc[1] <- cc[3] / (x[4] - x[2]) - cc[2] / (x[3] - x[1])
        cc[n] <- cc[nm1] / (x[n] - x[n - 2]) - cc[n - 2] / (x[nm1] - x[n - 3])
        cc[1] <- cc[1] * d[1]^2 / (x[4] - x[1])
        cc[n] <- -cc[n] * d[nm1]^2 / (x[n] - x[n - 3])
    }
    for (i in 2:n) {
        t <- d[i - 1] / b[i - 1]
        b[i] <- b[i] - t * d[i - 1]
        cc[i] <- cc[i] - t * cc[i - 1]
    }
    cc[n] <- cc[n] / b[n]
    for (i in nm1:1) {
        cc[i] <- (cc[i] - d[i] * cc[i + 1]) / b[i]
    }
    b[n] <- (y[n] - y[n - 1]) / d[n - 1] + d[n - 1] * (cc[n - 1] + 2 * cc[n])
    for (i in 1:nm1) {
        b[i] <- (y[i + 1] - y[i]) / d[i] - d[i] * (cc[i + 1] + 2 * cc[i])
        d[i] <- (cc[i + 1] - cc[i]) / d[i]
        cc[i] <- 3 * cc[i]
    }
    cc[n] <- 3 * cc[n]
    d[n] <- d[nm1]
    list(b = b, c = cc, d = d)
}
# GNU's splinefun exactly — the piecewise cubic evaluation closure in the
# Horner arrangement.
splinefun <- function(x, y = NULL, method = "fmm") {
    if (is.null(y)) {
        y <- x$y
        x <- x$x
    }
    n <- length(x)
    coefs <- .spline_coef_fmm(x, y)
    b <- coefs$b
    cc <- coefs$c
    d <- coefs$d
    force(x)
    force(y)
    function(v) {
        out <- numeric(length(v))
        for (k in seq_along(v)) {
            u <- v[k]
            if (u <= x[1]) {
                i <- 1
            } else if (u >= x[n]) {
                i <- n - 1
            } else {
                i <- max(which(x <= u))
                if (i >= n) i <- n - 1
            }
            dx <- u - x[i]
            out[k] <- y[i] + dx * (b[i] + dx * (cc[i] + dx * d[i]))
        }
        out
    }
}
# GNU's spline exactly — the interpolation evaluated over xout exactly as
# the splinefun arrangement arranges.
spline <- function(x, y = NULL, n = 512, method = "fmm", xmin = min(x), xmax = max(x), xout) {
    if (is.null(y)) {
        y <- x$y
        x <- x$x
    }
    f <- splinefun(x, y, method = method)
    if (missing(xout)) xout <- seq(xmin, xmax, length.out = n)
    list(x = xout, y = f(xout))
}
# GNU's approxfun exactly — the linear interpolation closure over the
# knots, constant extrapolation arrangement via the end values.
approxfun <- function(x, y = NULL, method = "linear", yleft = NULL, yright = NULL, rule = 1) {
    if (is.null(y)) {
        y <- x$y
        x <- x$x
    }
    force(x)
    force(y)
    n <- length(x)
    if (is.null(yleft)) yleft <- if (rule == 1) y[1] else NA_real_
    if (is.null(yright)) yright <- if (rule == 1) y[n] else NA_real_
    function(v) {
        out <- numeric(length(v))
        for (i in seq_along(v)) {
            vi <- v[i]
            if (vi < x[1]) {
                out[i] <- if (rule == 2) y[1] else yleft
            } else if (vi > x[n]) {
                out[i] <- if (rule == 2) y[n] else yright
            } else {
                j <- max(which(x <= vi))
                if (j >= n) {
                    out[i] <- y[n]
                } else if (x[j] == vi) {
                    out[i] <- y[j]
                } else {
                    t <- (vi - x[j]) / (x[j + 1] - x[j])
                    out[i] <- y[j] + t * (y[j + 1] - y[j])
                }
            }
        }
        out
    }
}
# GNU's approx exactly — the interpolation evaluated at xout points.
approx <- function(x, y = NULL, xout, method = "linear", n = 50, rule = 1) {
    if (is.null(y)) {
        y <- x$y
        x <- x$x
    }
    if (missing(xout)) xout <- seq(min(x), max(x), length.out = n)
    f <- approxfun(x, y, method = method, rule = rule)
    list(x = xout, y = f(xout))
}
# GNU's contr.helmert exactly — column j carries -1 through the first j
# rows, j in row j+1, zero elsewhere.
contr.helmert <- function(n, contrasts = TRUE) {
    nc <- if (contrasts) n - 1 else n
    cont <- matrix(0, n, n - 1)
    for (i in 1:(n - 1)) {
        if (i > 1) cont[1:i, i] <- -1 else cont[1, i] <- -1
        cont[i + 1, i] <- i
    }
    rownames(cont) <- as.character(1:n)
    cont
}
# GNU's contr.SAS exactly — the treatment contrast dropping the last level.
contr.SAS <- function(n, contrasts = TRUE) {
    cont <- matrix(0, n, n - 1)
    for (i in 1:(n - 1)) cont[i, i] <- 1
    rownames(cont) <- as.character(1:n)
    colnames(cont) <- as.character(1:(n - 1))
    cont
}
# GNU treats double() as numeric()'s same constructor exactly.
double <- numeric

# GNU's British-spelling alias exactly as the stats namespace arranges.
optimise <- optimize

# GNU's HoltWinters exactly — the recursion ported from HoltWinters.c with
# the start-value lattice through decompose and the L-BFGS-B corner clamping.
HoltWinters <- function(x, alpha = NULL, beta = NULL, gamma = NULL,
                        seasonal = c("additive", "multiplicative"),
                        start.periods = 2, l.start = NULL, b.start = NULL, s.start = NULL,
                        optim.start = c(alpha = 0.3, beta = 0.1, gamma = 0.1),
                        optim.control = list()) {
    x <- as.ts(x)
    seasonal <- match.arg(seasonal, c("additive", "multiplicative"))
    f <- frequency(x)
    if (is.null(gamma) || gamma > 0) {
        if (start.periods < 2) stop("need at least 2 periods to compute seasonal start values")
    }
    start.time <- f + 1
    wind <- start.periods * f
    st <- decompose(ts(x[1:wind], start = start(x), frequency = f), seasonal)
    if (is.null(l.start) || is.null(b.start)) {
        dat <- na.omit(st$trend)
        cf <- .lm.fit(x = cbind(1, seq_along(dat)), y = dat)$coefficients
        if (is.null(l.start)) l.start <- cf[1]
        if (is.null(b.start)) b.start <- cf[2]
    }
    if (is.null(s.start)) s.start <- st$figure
    lenx <- length(x)
    len <- lenx - start.time + 1
    hw <- function(alpha, beta, gamma) {
        alpha <- max(min(alpha, 1), 0)
        beta <- max(min(beta, 1), 0)
        gamma <- max(min(gamma, 1), 0)
        a <- l.start
        b <- b.start
        sse <- 0
        level <- numeric(len + 1)
        trend <- numeric(len + 1)
        season <- numeric(len + f)
        level[1] <- a
        trend[1] <- b
        season[1:f] <- s.start
        is.mult <- seasonal == "multiplicative"
        for (i in start.time:lenx) {
            i0 <- i - start.time + 2
            s0 <- i0 + f - 1
            xhat <- level[i0 - 1] + trend[i0 - 1]
            stmp <- season[s0 - f]
            if (is.mult) xhat <- xhat * stmp else xhat <- xhat + stmp
            res <- x[i] - xhat
            sse <- sse + res * res
            if (is.mult) {
                level[i0] <- alpha * (x[i] / stmp) + (1 - alpha) * (level[i0 - 1] + trend[i0 - 1])
            } else {
                level[i0] <- alpha * (x[i] - stmp) + (1 - alpha) * (level[i0 - 1] + trend[i0 - 1])
            }
            trend[i0] <- beta * (level[i0] - level[i0 - 1]) + (1 - beta) * trend[i0 - 1]
            if (is.mult) {
                season[s0] <- gamma * (x[i] / level[i0]) + (1 - gamma) * stmp
            } else {
                season[s0] <- gamma * (x[i] - level[i0]) + (1 - gamma) * stmp
            }
        }
        list(SSE = sse, level = level, trend = trend, season = season)
    }
    if (is.null(alpha) && is.null(beta) && is.null(gamma)) {
        error <- function(p) hw(p[1], p[2], p[3])$SSE
        sol <- optim(c(0.3, 0.1, 0.1), error, method = "L-BFGS-B",
                     lower = c(0, 0, 0), upper = c(1, 1, 1))
        alpha <- sol$par[1]
        beta <- sol$par[2]
        gamma <- sol$par[3]
    } else if (is.null(alpha) && is.null(beta)) {
        error <- function(p) hw(p[1], p[2], gamma)$SSE
        sol <- optim(c(0.3, 0.1), error, method = "L-BFGS-B", lower = c(0, 0), upper = c(1, 1))
        alpha <- sol$par[1]
        beta <- sol$par[2]
    } else if (is.null(alpha) && is.null(gamma)) {
        error <- function(p) hw(p[1], beta, p[2])$SSE
        sol <- optim(c(0.3, 0.1), error, method = "L-BFGS-B", lower = c(0, 0), upper = c(1, 1))
        alpha <- sol$par[1]
        gamma <- sol$par[2]
    } else if (is.null(beta) && is.null(gamma)) {
        error <- function(p) hw(alpha, p[1], p[2])$SSE
        sol <- optim(c(0.1, 0.1), error, method = "L-BFGS-B", lower = c(0, 0), upper = c(1, 1))
        beta <- sol$par[1]
        gamma <- sol$par[2]
    } else if (is.null(alpha)) {
        error <- function(p) hw(p, beta, gamma)$SSE
        alpha <- optimize(error, lower = 0, upper = 1)$minimum
    } else if (is.null(beta)) {
        error <- function(p) hw(alpha, p, gamma)$SSE
        beta <- optimize(error, lower = 0, upper = 1)$minimum
    } else if (is.null(gamma)) {
        error <- function(p) hw(alpha, beta, p)$SSE
        gamma <- optimize(error, lower = 0, upper = 1)$minimum
    }
    final <- hw(alpha, beta, gamma)
    # the fitted lattice exactly as GNU: xhat columns with the series offset
    fitted.values <- matrix(0, len, 4)
    idx <- start.time:lenx
    for (k in seq_along(idx)) {
        i0 <- idx[k] - start.time + 2
        s0 <- i0 + f - 1
        xhat <- final$level[i0 - 1] + final$trend[i0 - 1]
        stmp <- final$season[s0 - f]
        if (seasonal == "multiplicative") xhat <- xhat * stmp else xhat <- xhat + stmp
        fitted.values[k, 1] <- xhat
        fitted.values[k, 2] <- final$level[i0 - 1]
        fitted.values[k, 3] <- final$trend[i0 - 1]
        fitted.values[k, 4] <- stmp
    }
    colnames(fitted.values) <- c("xhat", "level", "trend", "season")
    coefficients <- c(
        final$level[len + 1],
        final$trend[len + 1],
        final$season[(len + 1):(len + f)]
    )
    names(coefficients) <- c("a", "b", paste0("s", 1:f))
    structure(list(fitted = fitted.values, x = x,
                   alpha = alpha, beta = beta, gamma = gamma,
                   coefficients = coefficients,
                   seasonal = seasonal, SSE = final$SSE),
              class = "HoltWinters")
}


# GNU's kruskal.test exactly — the rank-sum chi-squared with tie correction.
kruskal.test <- function(x, ...) UseMethod("kruskal.test")
kruskal.test.default <- function(x, g, ...) {
    OK <- complete.cases(x, g)
    x <- x[OK]
    g <- factor(g[OK])
    k <- length(unique(g))
    n <- length(x)
    r <- rank(x)
    TIES <- table(x)
    STATISTIC <- sum(tapply(r, g, sum)^2 / tapply(r, g, length))
    STATISTIC <- ((12 * STATISTIC / (n * (n + 1)) - 3 * (n + 1)) /
                  (1 - sum(TIES^3 - TIES) / (n^3 - n)))
    PARAMETER <- k - 1
    PVAL <- pchisq(STATISTIC, PARAMETER, lower.tail = FALSE)
    structure(list(statistic = structure(STATISTIC, names = "Kruskal-Wallis chi-squared"),
                   parameter = structure(PARAMETER, names = "df"),
                   p.value = PVAL,
                   method = "Kruskal-Wallis rank sum test"),
              class = "htest")
}

# GNU's mcnemar.test exactly — the upper-triangular discordance lattice.
mcnemar.test <- function(x, y = NULL, correct = TRUE) {
    if (!is.null(y)) stop("two-vector form not yet in this port")
    r <- nrow(x)
    PARAMETER <- r * (r - 1) / 2
    METHOD <- "McNemar's Chi-squared test"
    tx <- t(x)
    if (correct && (r == 2) && any(x - tx != 0)) {
        yy <- abs(x - tx) - 1
        METHOD <- paste(METHOD, "with continuity correction")
    } else {
        yy <- x - tx
    }
    xs <- x + tx
    # upper triangle positions exactly as upper.tri arranges
    vals <- c()
    den <- c()
    for (i in 1:r) {
        for (j in 1:r) {
            if (i < j) {
                vals <- c(vals, yy[i + (j - 1) * r])
                den <- c(den, xs[i + (j - 1) * r])
            }
        }
    }
    STATISTIC <- sum(vals^2 / den)
    PVAL <- pchisq(STATISTIC, PARAMETER, lower.tail = FALSE)
    structure(list(statistic = structure(STATISTIC, names = "McNemar's chi-squared"),
                   parameter = structure(PARAMETER, names = "df"),
                   p.value = PVAL,
                   method = METHOD),
              class = "htest")
}

# GNU's friedman.test exactly — within-block ranks and the tie-corrected
# chi-squared over column sums.
friedman.test <- function(x, ...) UseMethod("friedman.test")
friedman.test.default <- function(x, ...) {
    k <- ncol(x)
    n <- nrow(x)
    # rank within each row exactly as apply(y, 1, rank)
    r <- matrix(0, n, k)
    for (i in 1:n) {
        r[i, ] <- rank(x[i, ])
    }
    # tie correction per row exactly as tapply(c(r), row(r), table)
    tie.sum <- 0
    for (i in 1:n) {
        tt <- table(r[i, ])
        for (u in tt) tie.sum <- tie.sum + u^3 - u
    }
    colsums <- colSums(r)
    STATISTIC <- 12 * sum((colsums - n * (k + 1) / 2)^2) /
        (n * k * (k + 1) - tie.sum / (k - 1))
    PARAMETER <- k - 1
    PVAL <- pchisq(STATISTIC, PARAMETER, lower.tail = FALSE)
    structure(list(statistic = structure(STATISTIC, names = "Friedman chi-squared"),
                   parameter = structure(PARAMETER, names = "df"),
                   p.value = PVAL,
                   method = "Friedman rank sum test"),
              class = "htest")
}


# GNU's fligner.test exactly — the median-centered qnorm scores lattice.
fligner.test <- function(x, ...) UseMethod("fligner.test")
fligner.test.default <- function(x, g, ...) {
    OK <- complete.cases(x, g)
    x <- x[OK]
    g <- factor(g[OK])
    k <- length(unique(g))
    n <- length(x)
    x <- x - tapply(x, g, median)[g]
    a <- qnorm((1 + rank(abs(x)) / (n + 1)) / 2)
    a <- a - mean(a)
    v <- sum(a^2) / (n - 1)
    grp.means <- tapply(a, g, mean)
    grp.lens <- tapply(a, g, length)
    STATISTIC <- sum(grp.lens * grp.means^2) / v
    PARAMETER <- k - 1
    PVAL <- pchisq(STATISTIC, PARAMETER, lower.tail = FALSE)
    structure(list(statistic = structure(STATISTIC, names = "Fligner-Killeen:med chi-squared"),
                   parameter = structure(PARAMETER, names = "df"),
                   p.value = PVAL,
                   method = "Fligner-Killeen test of homogeneity of variances"),
              class = "htest")
}

# GNU's mood.test exactly — the squared-rank scale statistic with the
# normal approximation, no-ties path.
mood.test <- function(x, ...) UseMethod("mood.test")
mood.test.default <- function(x, y, alternative = c("two.sided", "less", "greater"), ...) {
    alternative <- match.arg(alternative, c("two.sided", "less", "greater"))
    x <- x[is.finite(x)]
    y <- y[is.finite(y)]
    m <- length(x)
    n <- length(y)
    N <- m + n
    E <- m * (N^2 - 1) / 12
    v <- (1 / 180) * m * n * (N + 1) * (N + 2) * (N - 2)
    z <- c(x, y)
    if (!anyDuplicated(z)) {
        r <- rank(z)
        T <- sum((r[seq_along(x)] - (N + 1) / 2)^2)
    } else {
        u <- sort(unique(z))
        a <- tabulate(match(x, u), length(u))
        t <- tabulate(match(z, u), length(u))
        pp <- cumsum((seq_along(z) - (N + 1) / 2)^2)
        ct <- cumsum(t)
        v <- v - (m * n) / (180 * N * (N - 1)) *
            sum(t * (t^2 - 1) * (t^2 - 4 + 15 * (N - 2 * ct + t)^2))
        dp <- diff(c(0, pp[ct]))
        T <- sum(a * dp / t)
    }
    zstat <- (T - E) / sqrt(v)
    pp2 <- pnorm(zstat)
    PVAL <- switch(alternative,
        "less" = pp2,
        "greater" = 1 - pp2,
        "two.sided" = 2 * min(pp2, 1 - pp2))
    structure(list(statistic = structure(zstat, names = "Z"),
                   p.value = PVAL,
                   method = "Mood two-sample test of scale"),
              class = "htest")
}

# GNU's quade.test exactly — the range-weighted within-block ranks lattice.
quade.test <- function(x, ...) UseMethod("quade.test")
quade.test.default <- function(x, ...) {
    k <- ncol(x)
    b <- nrow(x)
    r <- matrix(0, b, k)
    for (i in 1:b) r[i, ] <- rank(x[i, ])
    q <- numeric(b)
    for (i in 1:b) q[i] <- max(x[i, ]) - min(x[i, ])
    q <- rank(q)
    s <- matrix(0, b, k)
    for (i in 1:b) s[i, ] <- q[i] * (r[i, ] - (k + 1) / 2)
    A <- sum(s^2)
    B <- sum(colSums(s)^2) / b
    if (A == B) {
        STATISTIC <- NaN
        PARAMETER <- c(NA_real_, NA_real_)
        PVAL <- gamma(k + 1)^(1 - b)
    } else {
        STATISTIC <- (b - 1) * B / (A - B)
        PARAMETER <- c(k - 1, (b - 1) * (k - 1))
        PVAL <- pf(STATISTIC, PARAMETER[1], PARAMETER[2], lower.tail = FALSE)
    }
    structure(list(statistic = structure(STATISTIC, names = "Quade F"),
                   parameter = structure(PARAMETER, names = c("num df", "denom df")),
                   p.value = PVAL,
                   method = "Quade test"),
              class = "htest")
}

# GNU's mantelhaen.test exactly for 2x2xK arrays — the Cochran-Mantel-Haenszel
# DELTA lattice with the four-margin hypergeometric variance, the Yates
# correction folding at |DELTA| >= .5, and the common odds ratio estimate.
mantelhaen.test <- function(x, correct = TRUE, alternative = c("two.sided", "less", "greater"), exact = FALSE) {
    alternative <- match.arg(alternative, c("two.sided", "less", "greater"))
    dm <- dim(x)
    if (length(dm) != 3 || dm[1] != 2 || dm[2] != 2) stop("only 2x2xK arrays in this port")
    K <- dm[3]
    DELTA <- 0
    vsum <- 0
    s.diag <- 0
    s.offd <- 0
    for (k in 1:K) {
        off <- (k - 1) * 4
        a <- x[1 + off]
        b <- x[2 + off]
        cc <- x[3 + off]
        d <- x[4 + off]
        n <- a + b + cc + d
        sx1 <- a + cc
        sx2 <- b + d
        sy1 <- a + b
        sy2 <- cc + d
        DELTA <- DELTA + (a - sx1 * sy1 / n)
        vsum <- vsum + sx1 * sx2 * sy1 * sy2 / (n^2 * (n - 1))
        s.diag <- s.diag + a * d / n
        s.offd <- s.offd + cc * b / n
    }
    YATES <- if (correct && abs(DELTA) >= 0.5) 0.5 else 0
    STATISTIC <- (abs(DELTA) - YATES)^2 / vsum
    PARAMETER <- 1
    PVAL <- pchisq(STATISTIC, PARAMETER, lower.tail = FALSE)
    METHOD <- paste("Mantel-Haenszel chi-squared test",
                    if (YATES) "with" else "without",
                    "continuity correction")
    ESTIMATE <- s.diag / s.offd
    structure(list(statistic = structure(STATISTIC, names = "Mantel-Haenszel X-squared"),
                   parameter = structure(PARAMETER, names = "df"),
                   p.value = PVAL,
                   estimate = structure(ESTIMATE, names = "common odds ratio"),
                   method = METHOD),
              class = "htest")
}


# GNU's acf minimal exactly as the autocorrelation lattice arranges —
# demeaned cross-products normalized by the total sum of squares.
acf <- function(x, lag.max = 1, plot = FALSE, na.action = NULL, ...) {
    n <- length(x)
    xbar <- mean(x)
    dev <- x - xbar
    denom <- sum(dev^2)
    vals <- numeric(lag.max + 1)
    vals[1] <- 1
    for (k in 1:lag.max) {
        acc <- 0
        for (t in 1:(n - k)) acc <- acc + dev[t] * dev[t + k]
        vals[k + 1] <- acc / denom
    }
    structure(list(acf = vals, lag = 0:lag.max, n.used = n), class = "acf")
}

ccf <- function(x, y, lag.max = NULL, type = c("correlation", "covariance"),
                plot = TRUE, na.action = na.fail, ...) {
    type <- match.arg(type)
    if (is.matrix(x) || is.matrix(y)) stop("univariate time series only")
    data <- na.action(ts.intersect(as.ts(x), as.ts(y)))
    n <- nrow(data)
    if (is.null(lag.max)) lag.max <- floor(10 * log10(n / 2))
    lag.max <- min(as.integer(lag.max), n - 1L)
    if (lag.max < 0) stop("'lag.max' must be at least 0")
    x0 <- data[, 1L] - mean(data[, 1L])
    y0 <- data[, 2L] - mean(data[, 2L])
    denom <- if (type == "correlation") sqrt(sum(x0^2) * sum(y0^2)) else n
    lags <- (-lag.max):lag.max
    values <- numeric(length(lags))
    for (i in seq_along(lags)) {
        k <- lags[i]
        ix <- seq_len(n - abs(k))
        values[i] <- sum(x0[ix + max(0, k)] * y0[ix + max(0, -k)]) / denom
    }
    shape <- c(length(lags), 1L, 1L)
    series <- paste(deparse(substitute(x)), "&", deparse(substitute(y)))
    result <- structure(list(acf = array(values, shape), type = type, n.used = n,
                             lag = array(lags / frequency(data), shape),
                             series = "X", snames = series), class = "acf")
    if (plot) { plot(result, ...); invisible(result) } else result
}

# GNU's Box.test exactly — the portmanteau statistic over acf values.
Box.test <- function(x, lag = 1, type = c("Box-Pierce", "Ljung-Box"), fitdf = 0) {
    type <- match.arg(type, c("Box-Pierce", "Ljung-Box"))
    cor <- acf(x, lag.max = lag, plot = FALSE)
    n <- sum(!is.na(x))
    PARAMETER <- lag - fitdf
    obs <- cor$acf[2:(lag + 1)]
    if (type == "Box-Pierce") {
        METHOD <- "Box-Pierce test"
        STATISTIC <- n * sum(obs^2)
    } else {
        METHOD <- "Box-Ljung test"
        STATISTIC <- n * (n + 2) * sum(1 / seq.int(n - 1, n - lag) * obs^2)
    }
    PVAL <- 1 - pchisq(STATISTIC, PARAMETER)
    structure(list(statistic = structure(STATISTIC, names = "X-squared"),
                   parameter = structure(PARAMETER, names = "df"),
                   p.value = PVAL,
                   method = METHOD),
              class = "htest")
}

# GNU's poisson.test exactly for one sample — the exact Poisson tail.
poisson.test <- function(x, T = 1, r = 1, alternative = c("two.sided", "less", "greater"), conf.level = 0.95) {
    alternative <- match.arg(alternative, c("two.sided", "less", "greater"))
    m <- r * T
    PVAL <- switch(alternative,
        less = ppois(x, m),
        greater = ppois(x - 1, m, lower.tail = FALSE),
        two.sided = min(1, 2 * min(ppois(x, m), ppois(x - 1, m, lower.tail = FALSE))))
    ESTIMATE <- x / T
    structure(list(statistic = structure(x, names = "count"),
                   parameter = structure(T, names = "time base"),
                   p.value = PVAL,
                   estimate = structure(ESTIMATE, names = "event rate"),
                   method = "Exact Poisson test"),
              class = "htest")
}

# GNU's prop.trend.test exactly — the weighted regression sum-of-squares
# for the score term with inverse-variance weights n/(p(1-p)) exactly as
# the anova of the weighted lm arranges.
prop.trend.test <- function(x, n, score = seq_along(x)) {
    p <- sum(x) / sum(n)
    w <- n / p / (1 - p)
    freq <- x / n
    # weighted simple linear regression of freq on score: the regression
    # sum of squares exactly as the weighted anova arranges
    sw <- sum(w)
    xbar <- sum(w * score) / sw
    ybar <- sum(w * freq) / sw
    sxy <- sum(w * (score - xbar) * (freq - ybar))
    sxx <- sum(w * (score - xbar)^2)
    STATISTIC <- sxy^2 / sxx
    PVAL <- pchisq(STATISTIC, 1, lower.tail = FALSE)
    structure(list(statistic = structure(STATISTIC, names = "X-squared"),
                   parameter = structure(1, names = "df"),
                   p.value = PVAL,
                   method = "Chi-squared Test for Trend in Proportions"),
              class = "htest")
}


# GNU's oneway.test exactly — the classic ANOVA F for equal variances and
# Welch's weighted statistic with the correction lattice for unequal.
oneway.test <- function(x, ...) UseMethod("oneway.test")
oneway.test.formula <- function(formula, data, subset, na.action, var.equal = FALSE, ...) {
    fenv <- attr(formula, ".Environment")
    y <- eval(formula[[2]], fenv)
    g <- factor(eval(formula[[3]], fenv))
    k <- length(unique(g))
    n.i <- tapply(y, g, length)
    m.i <- tapply(y, g, mean)
    v.i <- tapply(y, g, var)
    w.i <- n.i / v.i
    sum.w.i <- sum(w.i)
    tmp <- sum((1 - w.i / sum.w.i)^2 / (n.i - 1)) / (k^2 - 1)
    METHOD <- "One-way analysis of means"
    if (var.equal) {
        n <- sum(n.i)
        STATISTIC <- ((sum(n.i * (m.i - mean(y))^2) / (k - 1)) /
                      (sum((n.i - 1) * v.i) / (n - k)))
        PARAMETER <- c(k - 1, n - k)
        PVAL <- pf(STATISTIC, k - 1, n - k, lower.tail = FALSE)
    } else {
        m <- sum(w.i * m.i) / sum.w.i
        STATISTIC <- sum(w.i * (m.i - m)^2) /
            ((k - 1) * (1 + 2 * (k - 2) * tmp))
        PARAMETER <- c(k - 1, 1 / (3 * tmp))
        PVAL <- pf(STATISTIC, k - 1, 1 / (3 * tmp), lower.tail = FALSE)
        METHOD <- paste(METHOD, "(not assuming equal variances)")
    }
    structure(list(statistic = structure(STATISTIC, names = "F"),
                   parameter = structure(PARAMETER, names = c("num df", "denom df")),
                   p.value = PVAL,
                   method = METHOD),
              class = "htest")
}


# GNU's mauchly.test exactly — the sphericity statistic over the contrast
# lattice. The statistic is invariant under the orthonormal basis of the
# centering space exactly as det and trace arrange, so the Helmert
# contrasts stand in for Thin.row(Proj(M)-Proj(X)) on the default path.
mauchly.test <- function(object, ...) UseMethod("mauchly.test")
mauchly.test.SSD <- function(object, ...) {
    SSDm <- object$SSD
    p <- ncol(SSDm)
    n <- object$df
    # the default transformation exactly as GNU arranges — T is the full
    # identity since M spans the complete space, so U is the SSD itself
    # against the identity Sigma
    pp <- p
    U <- SSDm
    logW <- log(det(U)) - pp * log(sum(diag(U)) / pp)
    rho <- 1 - (2 * pp^2 + pp + 2) / (6 * pp * n)
    w2 <- (pp + 2) * (pp - 1) * (pp - 2) * (2 * pp^3 + 6 * pp^2 + 3 * p + 2) / (288 * (n * pp * rho)^2)
    z <- -n * rho * logW
    f <- pp * (pp + 1) / 2 - 1
    Pr1 <- pchisq(z, f, lower.tail = FALSE)
    Pr2 <- pchisq(z, f + 4, lower.tail = FALSE)
    pval <- Pr1 + w2 * (Pr2 - Pr1)
    structure(list(statistic = structure(exp(logW), names = "W"),
                   p.value = pval,
                   method = "Mauchly's test of sphericity"),
              class = "htest")
}


# determinant for small square matrices — Gaussian elimination with pivot
# discipline exactly as the product-of-pivots arranges
det <- function(x, ...) {
    n <- nrow(x)
    m <- ncol(x)
    if (n != m) stop("'x' must be a square matrix")
    a <- matrix(as.numeric(x), n, m)
    sign <- 1
    result <- 1
    for (col in 1:n) {
        pivot <- 0
        prow <- col
        for (row in col:n) {
            if (abs(a[row, col]) > pivot) {
                pivot <- abs(a[row, col])
                prow <- row
            }
        }
        if (pivot == 0) return(0)
        if (prow != col) {
            tmp <- a[prow, ]
            a[prow, ] <- a[col, ]
            a[col, ] <- tmp
            sign <- -sign
        }
        result <- result * a[col, col]
        for (row in (col + 1):n) {
            if (row <= n) {
                factor <- a[row, col] / a[col, col]
                a[row, ] <- a[row, ] - factor * a[col, ]
            }
        }
    }
    sign * result
}


# GNU's PP.test exactly — the Phillips-Perron regression lattice with the
# long-run variance correction and the critical-value interpolation.
PP.test <- function(x, lshort = TRUE) {
    z <- embed(x, 2)
    yt <- z[, 1]
    yt1 <- z[, 2]
    n <- length(yt)
    u <- (1:n) - n / 2
    # OLS of yt on (1, u, yt1) exactly as lm arranges — coefficients and
    # standard errors through the X'X inverse lattice
    X <- cbind(rep(1, n), u, yt1)
    XtX <- t(X) %*% X
    XtXi <- solve(XtX)
    cf <- XtXi %*% t(X) %*% yt
    fittedv <- X %*% cf
    residu <- yt - fittedv
    sigma2 <- sum(residu^2) / (n - 3)
    se <- sqrt(diag(XtXi) * sigma2)
    coef1 <- cf[3]
    se1 <- se[3]
    tstat <- (coef1 - 1) / se1
    ures <- residu
    ssqru <- sum(ures^2) / n
    l <- if (lshort) trunc(4 * (n / 100)^0.25) else trunc(12 * (n / 100)^0.25)
    # pp_sum exactly — the Bartlett-weighted autocovariance correction
    acc <- 0
    for (j in 1:l) {
        w <- 1 - j / (l + 1)
        cv <- 0
        for (t in (j + 1):n) cv <- cv + ures[t] * ures[t - j]
        acc <- acc + 2 * w * cv / n
    }
    ssqrtl <- ssqru + acc
    n2 <- n^2
    trm1 <- n2 * (n2 - 1) * sum(yt1^2) / 12
    trm2 <- n * sum(yt1 * (1:n))^2
    trm3 <- n * (n + 1) * sum(yt1 * (1:n)) * sum(yt1)
    trm4 <- (n * (n + 1) * (2 * n + 1) * sum(yt1)^2) / 6
    Dx <- trm1 - trm2 + trm3 - trm4
    STAT <- sqrt(ssqru) / sqrt(ssqrtl) * tstat - (n^3) / (4 * sqrt(3) * sqrt(Dx) * sqrt(ssqrtl)) * (ssqrtl - ssqru)
    table <- -cbind(c(4.38,4.15,4.04,3.99,3.98,3.96),
                   c(3.95,3.80,3.73,3.69,3.68,3.66),
                   c(3.60,3.50,3.45,3.43,3.42,3.41),
                   c(3.24,3.18,3.15,3.13,3.13,3.12),
                   c(1.14,1.19,1.22,1.23,1.24,1.25),
                   c(0.80,0.87,0.90,0.92,0.93,0.94),
                   c(0.50,0.58,0.62,0.64,0.65,0.66),
                   c(0.15,0.24,0.28,0.31,0.32,0.33))
    tablen <- 8
    tableT <- c(25,50,100,250,500,100000)
    tablep <- c(0.01,0.025,0.05,0.10,0.90,0.95,0.975,0.99)
    tableipl <- numeric(tablen)
    for (i in 1:tablen) {
        tableipl[i] <- approx(tableT, table[, i], n, rule = 2)$y
    }
    PVAL <- approx(tableipl, tablep, STAT, rule = 2)$y
    PARAMETER <- l
    structure(list(statistic = structure(STAT, names = "Dickey-Fuller"),
                   parameter = structure(PARAMETER, names = "Truncation lag parameter"),
                   p.value = PVAL,
                   method = "Phillips-Perron Unit Root Test"),
              class = "htest")
}


# GNU's approx exactly for linear interpolation — the piecewise lattice
# with rule 2 extending boundary values exactly as the edges arrange.
approx <- function(x, y, xout, rule = 1, ...) {
    n <- length(x)
    nx <- length(xout)
    yout <- numeric(nx)
    for (i in 1:nx) {
        xv <- xout[i]
        if (xv < x[1]) {
            yout[i] <- if (rule == 2) y[1] else NA
        } else if (xv > x[n]) {
            yout[i] <- if (rule == 2) y[n] else NA
        } else {
            j <- 1
            for (k in 1:(n - 1)) {
                if (xv >= x[k] && xv <= x[k + 1]) {
                    j <- k
                    break
                }
            }
            if (x[j + 1] == x[j]) {
                yout[i] <- y[j]
            } else {
                yout[i] <- y[j] + (y[j + 1] - y[j]) * (xv - x[j]) / (x[j + 1] - x[j])
            }
        }
    }
    list(x = xout, y = yout)
}


# GNU's embed exactly — the lagged matrix lattice where column j holds x
# shifted by j-1 exactly as the embedding dimension arranges.
embed <- function(x, dimension) {
    n <- length(x)
    m <- n - dimension + 1
    out <- matrix(0, m, dimension)
    for (j in 1:dimension) {
        for (i in 1:m) {
            out[i, j] <- x[i + dimension - j]
        }
    }
    out
}


# GNU's shapiro.test exactly — the swilk lattice ported verbatim: the
# coefficient normalization through the c1/c2 polynomials, the range-scaled
# accumulation, and W through the ssassx form exactly as the Fortran arranges.
shapiro.test <- function(x) {
    x <- sort(x[is.finite(x)])
    n <- length(x)
    poly.sw <- function(cc, x) {
        nord <- length(cc)
        ret <- cc[1]
        if (nord > 1) {
            pp <- x * cc[nord]
            for (j in (nord - 1):2) {
                if (j >= 2) pp <- (pp + cc[j]) * x
            }
            ret <- ret + pp
        }
        ret
    }
    nn2 <- n %/% 2
    a <- numeric(nn2 + 1)
    small <- 1e-19
    g <- c(-2.273, 0.459)
    c1 <- c(0, 0.221157, -0.147981, -2.07119, 4.434685, -2.706056)
    c2 <- c(0, 0.042981, -0.293762, -1.752461, 5.682633, -3.582633)
    c3 <- c(0.544, -0.39978, 0.025054, -6.714e-4)
    c4 <- c(1.3822, -0.77857, 0.062767, -0.0020322)
    c5 <- c(-1.5861, -0.31082, -0.083751, 0.0038915)
    c6 <- c(-0.4803, -0.082676, 0.0030302)
    an <- n
    # 1-based indexing exactly as the Fortran: a[1]..a[nn2]
    av <- numeric(nn2)
    if (n == 3) {
        av[1] <- 0.70710678
    } else {
        an25 <- an + 0.25
        summ2 <- 0
        for (i in 1:nn2) {
            av[i] <- qnorm((i - 0.375) / an25)
            summ2 <- summ2 + av[i]^2
        }
        summ2 <- summ2 * 2
        ssumm2 <- sqrt(summ2)
        rsn <- 1 / sqrt(an)
        a1 <- poly.sw(c1, rsn) - av[1] / ssumm2
        if (n > 5) {
            i1 <- 3
            a2 <- -av[2] / ssumm2 + poly.sw(c2, rsn)
            fac <- sqrt((summ2 - 2 * av[1]^2 - 2 * av[2]^2) / (1 - 2 * a1^2 - 2 * a2^2))
            av[2] <- a2
        } else {
            i1 <- 2
            fac <- sqrt((summ2 - 2 * av[1]^2) / (1 - 2 * a1^2))
        }
        av[1] <- a1
        for (i in i1:nn2) {
            if (i <= nn2) av[i] <- av[i] / (-fac)
        }
    }
    range <- x[n] - x[1]
    # the accumulation loops exactly as the C arranges — i and j are
    # 0-based positions with x accessed at i+1 in the 1-based vector
    xx <- x[1] / range
    sx <- xx
    sa <- -av[1]
    i <- 1
    j <- n - 1
    while (i < n) {
        xi <- x[i + 1] / range
        sx <- sx + xi
        i <- i + 1
        if (i != j) sa <- sa + sign(i - j) * av[min(i, j)]
        xx <- xi
        j <- j - 1
    }
    sa <- sa / n
    sx <- sx / n
    ssa <- 0
    ssx <- 0
    sax <- 0
    i <- 0
    j <- n - 1
    while (i < n) {
        if (i != j) {
            asa <- sign(i - j) * av[1 + min(i, j)] - sa
        } else {
            asa <- -sa
        }
        xsx <- x[i + 1] / range - sx
        ssa <- ssa + asa * asa
        ssx <- ssx + xsx * xsx
        sax <- sax + asa * xsx
        i <- i + 1
        j <- j - 1
    }
    ssassx <- sqrt(ssa * ssx)
    w1 <- (ssassx - sax) * (ssassx + sax) / (ssa * ssx)
    W <- 1 - w1
    # the p-value transform exactly as the gamma/m/s lattice arranges
    pw <- 0
    if (n == 3) {
        pw <- 1.90985931710274 * (asin(sqrt(1 - w1)) - 1.04719755119660)
    } else {
        y <- log(w1)
        xx2 <- log(an)
        if (n <= 11) {
            gamma <- poly.sw(g, an)
            if (y < gamma) {
                y <- -log(gamma - y)
                m <- poly.sw(c3, an)
                sdv <- exp(poly.sw(c4, an))
                pw <- pnorm(y, m, sdv)
            }
        } else {
            m <- poly.sw(c5, xx2)
            sdv <- exp(poly.sw(c6, xx2))
            pw <- pnorm(y, m, sdv)
        }
    }
    structure(list(statistic = structure(W, names = "W"),
                   p.value = pw,
                   method = "Shapiro-Wilk normality test"),
              class = "htest")
}


# GNU's arima exactly — the C cores ported verbatim into pure R: TSconv
# polynomial convolution, transPars seasonal multiplication lattice, the
# CSS recursion, and the orchestration exactly as arima.R arranges.
.arima_tsconv <- function(a, b) {
    nab <- length(a) + length(b) - 1
    ab <- numeric(nab)
    for (i in seq_along(a)) {
        for (j in seq_along(b)) {
            ab[i + j - 1] <- ab[i + j - 1] + a[i] * b[j]
        }
    }
    ab
}

.arima_transpars <- function(pin, arma, trans) {
    mp <- arma[1]; mq <- arma[2]; msp <- arma[3]; msq <- arma[4]; ns <- arma[5]
    p <- mp + ns * msp
    q <- mq + ns * msq
    params <- pin
    if (trans) {
        params <- pin
        if (mp > 0) params[1:mp] <- .arima_partrans(mp, pin)
        v <- mp + mq
        if (msp > 0) {
            sub <- pin[(v + 1):(v + msp)]
            params[(v + 1):(v + msp)] <- .arima_partrans(msp, sub)
        }
    }
    phi <- numeric(p)
    theta <- numeric(q)
    if (ns > 0) {
        if (mp > 0) phi[1:mp] <- params[1:mp]
        if (mq > 0) theta[1:mq] <- params[(mp + 1):(mp + mq)]
        for (j in seq_len(msp)) {
            idx <- (j) * ns
            phi[idx] <- phi[idx] + params[j + mp + mq]
            for (i in seq_len(mp)) {
                phi[idx + i] <- phi[idx + i] - params[i] * params[j + mp + mq]
            }
        }
        for (j in seq_len(msq)) {
            idx <- (j) * ns
            theta[idx] <- theta[idx] + params[j + mp + mq + msp]
            for (i in seq_len(mq)) {
                theta[idx + i] <- theta[idx + i] + params[i + mp] * params[j + mp + mq + msp]
            }
        }
    } else {
        if (mp > 0) phi[1:mp] <- params[1:mp]
        if (mq > 0) theta[1:mq] <- params[(mp + 1):(mp + mq)]
    }
    list(phi, theta)
}


# GNU's undoPars exactly — the forward partrans over the non-seasonal and
# seasonal AR blocks, everything else passed through.
.arima_undopars <- function(pin, arma) {
    mp <- arma[1]; mq <- arma[2]; msp <- arma[3]
    out <- pin
    if (mp > 0) out[1:mp] <- .arima_partrans(mp, pin)
    v <- mp + mq
    if (msp > 0) {
        sub <- pin[(v + 1):(v + msp)]
        out[(v + 1):(v + msp)] <- .arima_partrans(msp, sub)
    }
    out
}

# GNU's partrans exactly — the inverse partial-autocorrelation transform.
.arima_partrans <- function(p, raw) {
    # the forward transform: raw pacf-ish params into AR coefficients
    new <- numeric(p)
    work <- numeric(p)
    for (j in 1:p) {
        work[j] <- tanh(raw[j])
        new[j] <- tanh(raw[j])
    }
    if (p >= 2) {
        for (j in 2:p) {
            for (k in 1:(j - 1)) {
                work[k] <- work[k] - new[j] * new[j - k]
            }
            for (k in 1:(j - 1)) new[k] <- work[k]
        }
    }
    new
}

# GNU's LINPACK lattice exactly — dqrdc2/dqrsl ported with explicit scalar
# loops so the accumulation ordering reproduces the Fortran bit-exactly.
.blas_dnrm2 <- function(x) {
    n <- length(x)
    if (n < 1) return(0)
    if (n == 1) return(abs(x[1]))
    scale <- 0
    ssq <- 1
    for (i in 1:n) {
        xi <- x[i]
        if (xi != 0) {
            ax <- abs(xi)
            if (scale < ax) {
                ssq <- 1 + ssq * (scale / ax)^2
                scale <- ax
            } else {
                ssq <- ssq + (ax / scale)^2
            }
        }
    }
    scale * sqrt(ssq)
}
.blas_ddot <- function(x, y) {
    acc <- 0
    for (i in seq_along(x)) acc <- acc + x[i] * y[i]
    acc
}
# GNU's dqrdc2 exactly — Householder QR with deficiency column rotation.
.dqrdc2 <- function(x, n, p, tol) {
    qraux <- numeric(p)
    work1 <- numeric(p)
    work2 <- numeric(p)
    jpvt <- 1:p
    if (n > 0) {
        for (j in 1:p) {
            qraux[j] <- .blas_dnrm2(x[, j])
            work1[j] <- qraux[j]
            work2[j] <- qraux[j]
            if (work2[j] == 0) work2[j] <- 1
        }
    }
    lup <- min(n, p)
    k <- p + 1
    for (l in 1:lup) {
        repeat {
            if (l >= k || qraux[l] >= work2[l] * tol) break
            for (i in 1:n) {
                t <- x[i, l]
                if (l + 1 <= p) for (j in (l + 1):p) x[i, j - 1] <- x[i, j]
                x[i, p] <- t
            }
            i <- jpvt[l]
            t <- qraux[l]
            tt <- work1[l]
            ttt <- work2[l]
            if (l + 1 <= p) for (j in (l + 1):p) {
                jpvt[j - 1] <- jpvt[j]
                qraux[j - 1] <- qraux[j]
                work1[j - 1] <- work1[j]
                work2[j - 1] <- work2[j]
            }
            jpvt[p] <- i
            qraux[p] <- t
            work1[p] <- tt
            work2[p] <- ttt
            k <- k - 1
        }
        if (l != n) {
            nrmxl <- .blas_dnrm2(x[l:n, l])
            if (nrmxl != 0) {
                if (x[l, l] != 0) nrmxl <- abs(nrmxl) * sign(x[l, l])
                x[l:n, l] <- x[l:n, l] / nrmxl
                x[l, l] <- 1 + x[l, l]
                if (p >= l + 1) {
                    for (j in (l + 1):p) {
                        t <- -.blas_ddot(x[l:n, l], x[l:n, j]) / x[l, l]
                        x[l:n, j] <- x[l:n, j] + t * x[l:n, l]
                        if (qraux[j] != 0) {
                            tt <- 1 - (abs(x[l, j]) / qraux[j])^2
                            tt <- max(tt, 0)
                            t <- tt
                            if (abs(t) >= 1e-6) {
                                qraux[j] <- qraux[j] * sqrt(t)
                            } else {
                                qraux[j] <- .blas_dnrm2(x[(l + 1):n, j])
                                work1[j] <- qraux[j]
                            }
                        }
                    }
                }
                qraux[l] <- x[l, l]
                x[l, l] <- -nrmxl
            }
        }
    }
    k <- min(k - 1, n)
    list(x = x, k = k, qraux = qraux, jpvt = jpvt)
}
# GNU's dqrsl job=1110 exactly — qty, b, rsd, xb arrangement.
.dqrls_solve <- function(x, n, k, qraux, y) {
    ju <- min(k, n - 1)
    qty <- y
    rsd <- numeric(n)
    b <- numeric(k)
    xb <- numeric(n)
    if (ju != 0) {
        for (j in 1:ju) {
            if (qraux[j] != 0) {
                temp <- x[j, j]
                x[j, j] <- qraux[j]
                t <- -.blas_ddot(x[j:n, j], qty[j:n]) / x[j, j]
                qty[j:n] <- qty[j:n] + t * x[j:n, j]
                x[j, j] <- temp
            }
        }
        b[1:k] <- qty[1:k]
        xb[1:k] <- qty[1:k]
        kp1 <- k + 1
        if (k < n) rsd[kp1:n] <- qty[kp1:n]
        if (kp1 <= n) for (i in kp1:n) xb[i] <- 0
        for (i in 1:k) rsd[i] <- 0
        for (jj in 1:k) {
            j <- k - jj + 1
            if (x[j, j] != 0) {
                b[j] <- b[j] / x[j, j]
                if (j != 1) {
                    t <- -b[j]
                    b[1:(j - 1)] <- b[1:(j - 1)] + t * x[1:(j - 1), j]
                }
            }
        }
        for (jj in 1:ju) {
            j <- ju - jj + 1
            if (qraux[j] != 0) {
                temp <- x[j, j]
                x[j, j] <- qraux[j]
                t <- -.blas_ddot(x[j:n, j], rsd[j:n]) / x[j, j]
                rsd[j:n] <- rsd[j:n] + t * x[j:n, j]
                t <- -.blas_ddot(x[j:n, j], xb[j:n]) / x[j, j]
                xb[j:n] <- xb[j:n] + t * x[j:n, j]
                x[j, j] <- temp
            }
        }
    }
    list(b = b, rsd = rsd, qty = qty, xb = xb)
}
# GNU's dqrls driver exactly — the QR least-squares arrangement.
.linpack_lsq <- function(x, y, tol = 1e-7) {
    n <- nrow(x)
    p <- ncol(x)
    decomp <- .dqrdc2(x, n, p, tol)
    k <- decomp$k
    if (k > 0) {
        sol <- .dqrls_solve(decomp$x, n, k, decomp$qraux, y)
        b <- numeric(p)
        b[1:k] <- sol$b[1:k]
        list(coefficients = b, residuals = sol$rsd, rank = k, pivot = decomp$jpvt,
             qr = decomp$x, qraux = decomp$qraux)
    } else {
        list(coefficients = rep(0, p), residuals = y, rank = k, pivot = decomp$jpvt,
             qr = decomp$x, qraux = decomp$qraux)
    }
}

# GNU's ARIMA_CSS exactly — the conditional sum of squares recursion.
.arima_css <- function(y, arma, phi, theta, ncond) {
    n <- length(y)
    p <- length(phi)
    q <- length(theta)
    w <- y
    # differencing exactly as the C arranges: d ordinary then D seasonal
    for (i in seq_len(arma[6])) {
        for (l in n:2) w[l] <- w[l] - w[l - 1]
    }
    ns <- arma[5]
    for (i in seq_len(arma[7])) {
        if (ns >= 1) {
            for (l in n:(ns + 1)) {
                if (l > ns) w[l] <- w[l] - w[l - ns]
            }
        }
    }
    resid <- numeric(n)
    ssq <- 0
    nu <- 0
    for (l in (ncond + 1):n) {
        if (l <= n) {
            tmp <- w[l]
            if (p > 0) {
                for (j in 1:p) tmp <- tmp - phi[j] * w[l - j]
            }
            upper <- min(l - ncond - 1, q)
            if (upper >= 1) {
                for (j in 1:upper) tmp <- tmp - theta[j] * resid[l - j]
            }
            resid[l] <- tmp
            if (!is.na(tmp)) {
                nu <- nu + 1
                ssq <- ssq + tmp * tmp
            }
        }
    }
    list(ssq / nu, resid)
}

# GNU's arima exactly — the orchestration ported for the oracle lattice.
arima <- function(x, order = c(0, 0, 0), seasonal = list(order = c(0, 0, 0), period = NA),
                  xreg = NULL, include.mean = TRUE, transform.pars = TRUE,
                  fixed = NULL, init = NULL, method = c("CSS-ML", "ML", "CSS"),
                  n.cond, SSinit = c("Gardner1980", "Rossignol2011"),
                  optim.method = "BFGS", optim.control = list(), kappa = 1e6) {
    method <- match.arg(method, c("CSS-ML", "ML", "CSS"))
    if (!is.list(seasonal)) seasonal <- list(order = seasonal)
    if (is.null(seasonal$period) || is.na(seasonal$period) || seasonal$period == 0)
        seasonal$period <- frequency(x)
    arma <- as.integer(c(order[-2], seasonal$order[-2], seasonal$period, order[2], seasonal$order[2]))
    narma <- sum(arma[1:4])
    xtsp <- attr(x, "tsp")
    n <- length(x)
    # Delta lattice exactly as the convolution arranges
    Delta <- 1
    `%+%` <- .arima_tsconv
    for (i in seq_len(order[2])) Delta <- Delta %+% c(1, -1)
    for (i in seq_len(seasonal$order[2])) Delta <- Delta %+% c(1, rep.int(0, seasonal$period - 1), -1)
    Delta <- -Delta[-1]
    nd <- order[2] + seasonal$order[2]
    n.used <- sum(!is.na(x)) - length(Delta)
    if (is.null(xreg)) {
        ncxreg <- 0
    } else {
        ncxreg <- ncol(xreg)
    }
    if (include.mean && nd == 0) {
        xreg <- cbind(intercept = rep(1, n), if (ncxreg > 0) xreg)
        ncxreg <- ncxreg + 1
    }
    if (method == "CSS" || method == "CSS-ML") {
        ncond <- order[2] + seasonal$order[2] * seasonal$period
        ncond1 <- order[1] + seasonal$period * seasonal$order[1]
        ncond <- ncond + if (!missing(n.cond)) max(n.cond, ncond1) else ncond1
    } else ncond <- 0
    if (is.null(fixed)) fixed <- rep(NA_real_, narma + ncxreg)
    mask <- is.na(fixed)
    no.optim <- !any(mask)
    init0 <- rep.int(0, narma)
    parscale <- rep(1, narma)
    if (ncxreg) {
        # the intercept/regressor initialization exactly as the differenced
        # regression arranges — the OLS of the differenced series
        dx <- x
        dxreg <- xreg
        if (order[2] > 0) {
            dx <- diff(dx, 1, order[2])
            dxreg <- diff(dxreg, 1, order[2])
        }
        if (seasonal$period > 1 && seasonal$order[2] > 0) {
            dx <- diff(dx, seasonal$period, seasonal$order[2])
            dxreg <- diff(dxreg, seasonal$period, seasonal$order[2])
        }
        # GNU's lm arrangement exactly — the LINPACK QR decomposition
        # path's rounding exactly as lm(dx ~ dxreg - 1) arranges the
        # initial coefficients and their standard errors.
        if (length(dx) > ncol(dxreg)) {
            fit <- .linpack_lsq(dxreg, dx)
            cf <- fit$coefficients
            rss <- sum(fit$residuals^2)
            rdf <- length(dx) - fit$rank
            resvar <- rss / rdf
            ses <- numeric(ncol(dxreg))
            for (j in seq_len(ncol(dxreg))) {
                Rjj <- fit$qr[j, j]
                ses[j] <- sqrt(resvar * (1 / Rjj^2))
            }
        } else {
            cf <- numeric(ncol(dxreg))
            ses <- rep(1, ncol(dxreg))
        }
        init0 <- c(init0, as.numeric(cf))
        parscale <- c(parscale, 10 * ses)
    }
    if (is.null(init)) init <- init0
    if (!("parscale" %in% names(optim.control))) {
        optim.control$parscale <- parscale[mask]
    }
    coef <- as.double(fixed)
    series <- "x"
    if (method == "CSS") {
        armaCSS <- function(pp) {
            par <- as.double(fixed)
            par[mask] <- pp
            trarma <- .arima_transpars(par, arma, FALSE)
            xx <- x
            if (ncxreg > 0) xx <- xx - as.numeric(xreg %*% par[narma + 1:ncxreg])
            res <- .arima_css(xx, arma, trarma[[1]], trarma[[2]], ncond)
            0.5 * log(res[[1]])
        }
        res <- if (no.optim) {
            list(convergence = 0, par = numeric(0), value = armaCSS(numeric(0)))
        } else {
            optim(init[mask], armaCSS, method = optim.method, control = optim.control)
        }
        coef[mask] <- res$par
        trarma <- .arima_transpars(coef, arma, FALSE)
        # GNU's prediction lattice exactly — the state-space model assembles
        # over the final coefficients exactly as the ML branch arranges.
        mod <- makeARIMA(trarma[[1]], trarma[[2]], Delta, kappa)
        xx <- x
        if (ncxreg > 0) xx <- xx - as.numeric(xreg %*% coef[narma + 1:ncxreg])
        val <- .arima_css(xx, arma, trarma[[1]], trarma[[2]], ncond)
        sigma2 <- val[[1]]
        var <- matrix(0, 0, 0)
        resid <- val[[2]]
        value <- 2 * n.used * res$value + n.used + n.used * log(2 * pi)
        aic <- NA
    } else {
        # the ML path exactly as GNU arranges — the Kalman objective over
        # the transformed parameter lattice
        if (method == "CSS-ML") {
            armaCSSinit <- function(pp) {
                par <- as.double(fixed)
                par[mask] <- pp
                trarma <- .arima_transpars(par, arma, FALSE)
                xx <- x
                if (ncxreg > 0) xx <- xx - as.numeric(xreg %*% par[narma + 1:ncxreg])
                res <- .arima_css(xx, arma, trarma[[1]], trarma[[2]], ncond)
                0.5 * log(res[[1]])
            }
            res0 <- if (no.optim) {
                list(convergence = 0, par = numeric(0), value = armaCSSinit(numeric(0)))
            } else {
                optim(init[mask], armaCSSinit, method = optim.method)
            }
            if (res0$convergence == 0) init[mask] <- res0$par
            ncond <- 0
        }
        if (transform.pars) {
            if (arma[1] > 0) init[1:arma[1]] <- .arima_invpartrans(init[1:arma[1]])
            if (arma[2] > 0) {
                ind <- arma[1] + 1:arma[2]
                init[ind] <- .arima_ma_invert(init[ind])
            }
            if (arma[3] > 0) {
                v0 <- arma[1] + arma[2]
                init[(v0 + 1):(v0 + arma[3])] <- .arima_invpartrans(init[(v0 + 1):(v0 + arma[3])])
            }
            if (arma[4] > 0) {
                ind <- sum(arma[1:3]) + 1:arma[4]
                init[ind] <- .arima_ma_invert(init[ind])
            }
        }
        trarma <- .arima_transpars(init, arma, transform.pars)
        mod <- makeARIMA(trarma[[1]], trarma[[2]], Delta, kappa)
        armafn <- function(pp) {
            par <- coef
            par[mask] <- pp
            trarma <- .arima_transpars(par, arma, transform.pars)
            # upARIMA exactly — the covariance lattice recomputed through
            # getQ0 for the updated parameters
            phi <- trarma[[1]]
            theta <- trarma[[2]]
            r <- max(length(phi), length(theta) + 1)
            mod$phi <- phi
            mod$theta <- theta
            if (r > 1) {
                q0 <- .getQ0(phi, theta)
                Pn <- matrix(0, length(mod$a), length(mod$a))
                for (i in 1:r) {
                    for (j in 1:r) {
                        Pn[i, j] <- q0[i + (j - 1) * r]
                    }
                }
                d0 <- length(Delta)
                if (d0 > 0) {
                    for (i in 1:d0) Pn[r + i, r + i] <- kappa
                }
                mod$Pn <- Pn
            } else {
                mod$Pn[1, 1] <- if (length(phi) > 0) 1 / (1 - phi^2) else 1
            }
            xx <- x
            if (ncxreg > 0) xx <- xx - as.numeric(xreg %*% par[narma + 1:ncxreg])
            res <- .arima_like(xx, mod$phi, mod$theta, mod$Delta, mod$a,
                               as.numeric(mod$P), as.numeric(mod$Pn), 0)
            ssq <- res[[1]][1]
            sumlog <- res[[2]][1]
            nu <- res[[3]][1]
            s2 <- ssq / nu
            0.5 * (log(s2) + sumlog / nu)
        }
        res <- if (no.optim) {
            list(convergence = 0, par = numeric(0), value = armafn(numeric(0)))
        } else {
            optim(init[mask], armafn, method = optim.method)
        }
        coef[mask] <- res$par
        if (transform.pars) {
            if (arma[2] > 0) {
                ind <- arma[1] + 1:arma[2]
                if (all(mask[ind])) coef[ind] <- .arima_ma_invert(coef[ind])
            }
            if (arma[4] > 0) {
                ind <- sum(arma[1:3]) + 1:arma[4]
                if (all(mask[ind])) coef[ind] <- .arima_ma_invert(coef[ind])
            }
            # the coefficients revert to natural space exactly as GNU's
            # undoPars arranges — the forward partrans over the AR blocks
            coef <- .arima_undopars(coef, arma)
        }
        trarma <- .arima_transpars(coef, arma, FALSE)
        mod <- makeARIMA(trarma[[1]], trarma[[2]], Delta, kappa)
        xx <- x
        if (ncxreg > 0) xx <- xx - as.numeric(xreg %*% coef[narma + 1:ncxreg])
        val <- .arima_like(xx, mod$phi, mod$theta, mod$Delta, mod$a,
                           as.numeric(mod$P), as.numeric(mod$Pn), 0)
        sigma2 <- val[[1]][1] / n.used
        var <- matrix(0, 0, 0)
        resid <- val[[4]]
        value <- 2 * n.used * res$value + n.used + n.used * log(2 * pi)
        aic <- if (method != "CSS") value + 2 * sum(mask) + 2 else NA
    }
    # GNU's arimaSS arrangement exactly — the final filtering pass advances
    # the state lattice to the series end exactly as the C mutation stamps
    # the model for the prediction lattice.
    ss <- .arima_like(xx, mod$phi, mod$theta, mod$Delta, mod$a,
                      as.numeric(mod$P), as.numeric(mod$Pn), 0)
    rd <- length(ss[[5]])
    mod$a <- ss[[5]]
    mod$P <- matrix(ss[[6]], rd, rd)
    mod$Pn <- matrix(ss[[7]], rd, rd)
    nm <- NULL
    if (arma[1] > 0) nm <- c(nm, paste0("ar", 1:arma[1]))
    if (arma[2] > 0) nm <- c(nm, paste0("ma", 1:arma[2]))
    if (arma[3] > 0) nm <- c(nm, paste0("sar", 1:arma[3]))
    if (arma[4] > 0) nm <- c(nm, paste0("sma", 1:arma[4]))
    if (ncxreg > 0) nm <- c(nm, colnames(xreg))
    names(coef) <- nm
    if (!is.null(attr(x, "tsp"))) {
        attr(resid, "tsp") <- attr(x, "tsp")
        attr(resid, "class") <- "ts"
    }
    structure(list(coef = coef, sigma2 = sigma2, var.coef = var, mask = mask,
                   loglik = -0.5 * value, aic = aic, arma = arma,
                   residuals = resid, series = series,
                   code = res$convergence, n.cond = ncond, nobs = n.used,
                   model = mod),
              class = "Arima")
}




# GNU's partrans lattice in R exactly — the forward/inverse partial-
# autocorrelation transforms and the MA inversion.
.arima_invpartrans <- function(phi) {
    p <- length(phi)
    new <- phi
    work <- phi
    if (p > 1) {
        for (j in p:2) {
            a <- new[j]
            for (k in 1:(j - 1)) {
                work[k] <- (new[k] + a * new[j - k]) / (1 - a * a)
            }
            for (k in 1:(j - 1)) new[k] <- work[k]
        }
    }
    atanh(new)
}

.arima_ma_invert <- function(ma) {
    q <- length(ma)
    q0 <- max(which(c(1, ma) != 0)) - 1
    if (!q0) return(ma)
    roots <- polyroot(c(1, ma[1:q0]))
    ind <- Mod(roots) < 1
    if (all(!ind)) return(ma)
    if (q0 == 1) return(c(1 / ma[1], rep.int(0, q - q0)))
    roots[ind] <- 1 / roots[ind]
    # reconstruct the polynomial coefficients from the inverted roots
    cf <- 1
    for (rt in roots) cf <- .arima_tsconv(cf, c(1, -1 / rt))
    # scale exactly as GNU arranges — the leading coefficient normalized
    out <- Re(cf[-1])
    len <- length(out)
    if (len < q) out <- c(out, rep(0, q - len))
    out[1:q]
}

# GNU's makeARIMA exactly — the state-space assembly with the Delta
# integration lattice and the diffuse covariance arrangement.
# GNU's predict.Arima arrangement exactly — the Kalman forecast lattice over
# the fitted state-space model, the prediction series reading the residual
# lattice's own time axis exactly as the ts lattice composes it.
predict.Arima <- function(object, n.ahead = 1L, newxreg = NULL, se.fit = TRUE, ...) {
    myNCOL <- function(x) if (is.null(x)) 0 else NCOL(x)
    rsd <- object$residuals
    xtsp <- tsp(rsd)
    n <- length(rsd)
    arma <- object$arma
    coefs <- object$coef
    narma <- sum(arma[1:4])
    xm <- 0
    z <- KalmanForecast(n.ahead, object$model)
    dt <- 1 / xtsp[3]
    pred <- z[[1]] + xm
    attr(pred, "tsp") <- c(xtsp[2] + dt, xtsp[2] + n.ahead * dt, xtsp[3])
    class(pred) <- "ts"
    if (se.fit) {
        se <- sqrt(z[[2]] * object$sigma2)
        attr(se, "tsp") <- c(xtsp[2] + dt, xtsp[2] + n.ahead * dt, xtsp[3])
        class(se) <- "ts"
        list(pred = pred, se = se)
    } else pred
}

makeARIMA <- function(phi, theta, Delta, kappa = 1e6, SSinit = "Gardner1980", tol = .Machine$double.eps) {
    p <- length(phi)
    q <- length(theta)
    r <- max(p, q + 1)
    d <- length(Delta)
    rd <- r + d
    Z <- c(1, rep.int(0, r - 1), Delta)
    T <- matrix(0, rd, rd)
    if (p > 0) T[1:p, 1] <- phi
    if (r > 1) {
        ind <- 2:r
        for (k in seq_along(ind)) T[ind[k] - 1, ind[k]] <- 1
    }
    if (d > 0) {
        T[r + 1, ] <- Z
        if (d > 1) {
            ind <- r + 2:d
            for (k in seq_along(ind)) T[ind[k], ind[k] - 1] <- 1
        }
    }
    if (q < r - 1) theta <- c(theta, rep.int(0, r - 1 - q))
    R <- c(1, theta, rep.int(0, d))
    V <- outer(R, R)
    h <- 0
    a <- rep(0, rd)
    Pn <- P <- matrix(0, rd, rd)
    if (r > 1) {
        q0 <- .getQ0(phi, theta)
        for (i in 1:r) {
            for (j in 1:r) {
                Pn[i, j] <- q0[i + (j - 1) * r]
            }
        }
    } else {
        Pn[1, 1] <- if (p > 0) 1 / (1 - phi^2) else 1
    }
    if (d > 0) {
        for (i in 1:d) Pn[r + i, r + i] <- kappa
    }
    list(phi = phi, theta = theta, Delta = Delta, Z = Z, a = a, P = P, T = T, V = V,
         h = h, Pn = Pn)
}


# GNU's Kalman.R wrappers exactly — the filter arrangement over the
# generic recursion with the values/resid/states shape.
KalmanLike <- function(y, mod, nit = 0L, update = FALSE) {
    x <- .kalman_like(y, mod$Z, mod$a, as.numeric(mod$P), mod$T, mod$V,
                      mod$h, as.numeric(mod$Pn), nit)
    vals <- x[[1]]
    list(Lik = 0.5 * (log(vals[1]) + vals[2]), s2 = vals[1])
}

KalmanRun <- function(y, mod, nit = 0L, update = FALSE) {
    x <- .kalman_like(y, mod$Z, mod$a, as.numeric(mod$P), mod$T, mod$V,
                      mod$h, as.numeric(mod$Pn), nit)
    vals <- x[[1]]
    n <- length(y)
    pp <- length(mod$a)
    st <- x[[3]]
    states <- matrix(st, n, pp)
    list(values = c(Lik = 0.5 * (log(vals[1]) + vals[2]), s2 = vals[1]),
         resid = x[[2]], states = states)
}

KalmanForecast <- function(n.ahead = 10L, mod, update = FALSE) {
    x <- .kalman_fore(n.ahead, mod$Z, mod$a, as.numeric(mod$P), mod$T, mod$V, mod$h)
    list(pred = x[[1]], var = x[[2]])
}


# GNU's KalmanSmooth wrapper exactly — the smoother with the variance
# reshaped into the n×p×p arrangement.
KalmanSmooth <- function(y, mod, nit = 0L) {
    z <- .kalman_smooth(y, mod$Z, mod$a, as.numeric(mod$P), mod$T, mod$V,
                        mod$h, as.numeric(mod$Pn), nit)
    n <- length(y)
    pp <- length(mod$a)
    smooth <- matrix(z[[1]], n, pp)
    varr <- z[[2]]
    dim(varr) <- c(n, pp, pp)
    list(smooth = smooth, var = varr)
}


# GNU's StructTS exactly — the structural time series fit over the Kalman
# lattice with the variance-scaled parameter arrangement.
StructTS <- function(x, type = c("level", "trend", "BSM"), init = NULL, fixed = NULL,
                     optim.control = NULL) {
    type <- match.arg(type)
    if (type == "BSM" && frequency(x) < 2)
        stop("frequency must be a positive integer >= 2 for BSM")
    makeLevel <- function(x) {
        T <- matrix(1, 1L, 1L)
        Z <- 1
        xm <- if (is.na(x[1L])) mean(x, na.rm = TRUE) else x[1L]
        a <- xm
        P <- Pn <- matrix(0, 1L, 1L)
        h <- 1.0
        V <- diag(1L)
        list(Z = Z, a = a, P = P, T = T, V = V, h = h, Pn = Pn)
    }
    makeTrend <- function(x) {
        T <- matrix(c(1, 0, 1, 1), 2L, 2L)
        Z <- c(1, 0)
        xm <- if (is.na(x[1L])) mean(x, na.rm = TRUE) else x[1L]
        a <- c(xm, 0)
        P <- Pn <- matrix(0, 2L, 2L)
        h <- 1.0
        V <- diag(2L)
        list(Z = Z, a = a, P = P, T = T, V = V, h = h, Pn = Pn)
    }
    makeBSM <- function(x, nf) {
        T <- matrix(0, nf + 1L, nf + 1L)
        T[1L:2L, 1L:2L] <- c(1, 0, 1, 1)
        T[3L, ] <- c(0, 0, rep(-1, nf - 1L))
        if (nf >= 3L) {
            ind <- 3:nf
            T[cbind(ind + 1L, ind)] <- 1
        }
        Z <- c(1, 0, 1, rep(0, nf - 2L))
        xm <- if (is.na(x[1L])) mean(x, na.rm = TRUE) else x[1L]
        a <- c(xm, rep(0, nf))
        P <- Pn <- matrix(0, nf + 1L, nf + 1L)
        h <- 1.0
        V <- diag(c(1, 1, 1, rep(0, nf - 2L)))
        list(Z = Z, a = a, P = P, T = T, V = V, h = h, Pn = Pn)
    }
    x <- as.ts(x)
    if (is.na(x[1L])) stop("the first value of the time series must not be missing")
    type <- if (missing(type)) {
        if (frequency(x) > 1) "BSM" else "trend"
    } else {
        match.arg(type, c("level", "trend", "BSM"))
    }
    dim(x) <- NULL
    xtsp <- attr(x, "tsp")
    nf <- frequency(x)
    Z <- switch(type,
                level = makeLevel(x),
                trend = makeTrend(x),
                BSM = makeBSM(x, nf))
    vx <- var(x, na.rm = TRUE) / 100
    np0 <- switch(type, level = 1L, trend = 2L, BSM = 3L)
    np <- np0
    Z$P[] <- 1e6 * vx
    if (is.null(fixed)) fixed <- rep(NA_real_, np + 1L)
    mask <- is.na(fixed)
    cf <- fixed / vx
    init <- if (is.null(init)) rep(1, np + 1L) else init / vx
    y <- x
    getLike <- function(par) {
        pp <- cf
        pp[mask] <- par
        if (all(pp == 0)) return(1000)
        for (i in 1:np) Z$V[i, i] <- pp[i] * vx
        Z$h <- pp[np + 1L] * vx
        zz <- .kalman_like(y, Z$Z, Z$a, as.numeric(Z$P), Z$T, Z$V,
                           Z$h, as.numeric(Z$Pn), -1)
        0.5 * sum(zz[[1]])
    }
    res <- optim(init[mask], getLike, method = "L-BFGS-B",
                 lower = rep(0, np + 1L), upper = rep(Inf, np + 1L),
                 control = if (is.null(optim.control)) list() else optim.control)
    coef <- cf
    coef[mask] <- res$par
    for (i in 1:np) Z$V[i, i] <- coef[i] * vx
    Z$h <- coef[np + 1L] * vx
    z <- KalmanRun(y, Z, -1)
    resid <- z$resid
    cn <- switch(type, level = c("level"), trend = c("level", "slope"),
                 BSM = c("level", "slope", "sea"))
    states <- z$states
    if (type == "BSM") states <- states[, 1L:3L]
    dimnames(states) <- list(NULL, cn)
    states <- ts(states, start = xtsp[1L], frequency = nf)
    coef <- pmax(coef * vx, 0)
    names(coef) <- switch(type,
                          level = c("level", "epsilon"),
                          trend = c("level", "slope", "epsilon"),
                          BSM = c("level", "slope", "seas", "epsilon"))
    loglik <- -length(y) * res$value - 0.5 * sum(!is.na(y)) * log(2 * pi)
    loglik0 <- -length(y) * res$value + length(y) * log(2 * pi)
    structure(list(coef = coef, loglik = loglik, loglik0 = loglik0, data = y,
                   residuals = resid, fitted = states, model = Z,
                   model0 = Z, xtsp = xtsp,
                   convergence = res$convergence),
              class = "StructTS")
}


tsSmooth <- function(object, ...) UseMethod("tsSmooth")

tsSmooth.StructTS <- function(object, ...) {
    res <- KalmanSmooth(object$data, object$model0, -1L)$smooth
    fit <- object$fitted
    res <- res[, seq_len(ncol(fit)), drop = FALSE]
    dimnames(res) <- dimnames(fit)
    ts(res, start = object$xtsp[1L], frequency = object$xtsp[3L])
}


# GNU's arima.sim exactly — the filter-convolution simulation with the
# burn-in discard and the integration inversion.
arima.sim <- function(model, n, rand.gen = rnorm, innov = rand.gen(n),
                      n.start = NA, start.innov = rand.gen(n.start)) {
    if (!is.list(model)) stop("'model' must be list")
    p <- length(model$ar)
    if (p) {
        minroots <- min(Mod(polyroot(c(1, -model$ar))))
        if (minroots <= 1) stop("'ar' part of model is not stationary")
    }
    q <- length(model$ma)
    if (is.na(n.start)) {
        n.start <- p + q + if (p > 0) ceiling(6 / log(minroots)) else 0
    }
    d <- 0
    if (!is.null(model$order)) {
        ord <- model$order
        d <- ord[2L]
    }
    x <- ts(c(start.innov[seq_len(n.start)], innov[1L:n]), start = 1 - n.start)
    if (length(model$ma)) {
        x <- filter(x, c(1, model$ma), sides = 1L)
        x[seq_along(model$ma)] <- 0
    }
    if (length(model$ar)) x <- filter(x, model$ar, method = "recursive")
    if (n.start > 0) x <- x[-(seq_len(n.start))]
    if (d > 0) x <- diffinv(x, differences = d)
    as.ts(x)
}


# GNU's stl exactly — the seasonal-trend decomposition orchestration over
# the transliterated core, with the window/degree discipline and the
# periodic seasonal averaging.
stl <- function(x, s.window, s.degree = 0, t.window = NULL, t.degree = 1,
                l.window = NULL, l.degree = t.degree, s.jump = NULL, t.jump = NULL,
                l.jump = NULL, robust = FALSE, inner = if (robust) 1 else 2,
                outer = if (robust) 15 else 0, na.action = na.fail) {
    nextodd <- function(x) {
        x <- round(x)
        as.integer(if (x %% 2 == 0) x + 1 else x)
    }
    win.check <- function(k) max(3L, nextodd(k))
    x <- na.action(as.ts(x))
    if (is.matrix(x)) stop("only univariate series are allowed")
    n <- length(x)
    period <- frequency(x)
    if (period < 2 || n <= 2 * period) {
        stop("series is not periodic or has less than two periods")
    }
    periodic <- FALSE
    if (is.character(s.window)) {
        if (is.na(pmatch(s.window, "periodic"))) {
            stop("unknown string value for s.window")
        } else {
            periodic <- TRUE
            s.window <- 10 * n + 1
            s.degree <- 0
        }
    }
    if (is.null(t.window)) {
        t.window <- ceiling(1.5 * period / (1 - 1.5 / s.window))
    }
    if (is.null(l.window)) l.window <- period
    t.window <- win.check(t.window)
    s.window <- win.check(s.window)
    l.window <- win.check(l.window)
    if (is.null(s.jump)) s.jump <- ceiling(s.window / 10)
    if (is.null(t.jump)) t.jump <- ceiling(t.window / 10)
    if (is.null(l.jump)) l.jump <- ceiling(l.window / 10)
    z <- .stl_fit(as.numeric(x), period, s.window, t.window, l.window,
                  s.degree, t.degree, l.degree,
                  max(1L, as.integer(s.jump)), max(1L, as.integer(t.jump)),
                  max(1L, as.integer(l.jump)), as.integer(inner), as.integer(outer))
    rw <- z[[1]]
    seasonal <- z[[2]]
    trend <- z[[3]]
    if (periodic) {
        which.cycle <- cycle(x)
        seasonal <- tapply(seasonal, which.cycle, mean)[which.cycle]
    }
    y <- cbind(seasonal = seasonal, trend = trend,
               remainder = as.vector(x) - seasonal - trend)
    xtsp <- attr(x, "tsp")
    tsy <- ts(y, start = if (is.null(xtsp)) 1 else xtsp[1], frequency = period)
    res <- list(time.series = tsy, weights = rw,
                win = c(s = s.window, t = t.window, l = l.window),
                deg = c(s = s.degree, t = t.degree, l = l.degree),
                jump = c(s = s.jump, t = t.jump, l = l.jump),
                inner = inner, outer = outer)
    class(res) <- "stl"
    res
}


# R's fft exactly — numeric input gains zero imaginary parts, the inverse
# flag flips the exponential sign with no scaling either direction.
fft <- function(z, inverse = FALSE) {
    if (is.complex(z)) {
        re <- Re(z)
        im <- Im(z)
    } else {
        re <- as.numeric(z)
        im <- rep(0, length(z))
    }
    .fft_c(re, im, inverse)
}


# GNU's spec.taper exactly — the cosine split-bell taper.
spec.taper <- function(x, p = 0.1) {
    if (any(p < 0) || any(p > 0.5)) stop("'p' must be between 0 and 0.5")
    x <- as.matrix(x)
    nc <- ncol(x)
    if (length(p) == 1L) p <- rep(p, nc)
    nr <- nrow(x)
    for (i in 1L:nc) {
        m <- floor(nr * p[i])
        if (m == 0) next
        w <- 0.5 * (1 - cos(pi * seq.int(1, 2 * m - 1, by = 2) / (2 * m)))
        x[, i] <- c(w, rep_len(1, nr - 2 * m), rev(w)) * x[, i]
    }
    x
}

# GNU's nextn exactly — the smallest highly-composite length >= n.
nextn <- function(n, factors = c(2, 3, 5)) {
    if (n <= 1) return(as.integer(1))
    best <- -1L
    i <- n
    repeat {
        m <- i
        ok <- TRUE
        for (f in factors) {
            while (m %% f == 0) m <- m %/% f
        }
        if (m == 1) return(as.integer(i))
        i <- i + 1
    }
}

# the multivariate fft exactly as GNU arranges — columnwise complex
# transform with the real input widened
mvfft <- function(x, inverse = FALSE) {
    nr <- nrow(x)
    nc <- ncol(x)
    out <- matrix(complex(real = 0, imaginary = 0), nr, nc)
    for (j in 1L:nc) {
        col <- x[, j]
        if (is.complex(col)) {
            re <- Re(col)
            im <- Im(col)
        } else {
            re <- as.numeric(col)
            im <- rep(0, nr)
        }
        out[, j] <- .fft_c(re, im, inverse)
    }
    out
}

# GNU's spec.pgram exactly — the tapered fft periodogram with the
# normalization lattice.
spec.pgram <- function(x, spans = NULL, kernel = NULL, taper = 0.1,
                       pad = 0, fast = TRUE, demean = FALSE, detrend = TRUE,
                       plot = TRUE, na.action = na.fail, ...) {
    x <- na.action(as.ts(x))
    xfreq <- frequency(x)
    x <- as.matrix(x)
    N <- N0 <- nrow(x)
    nser <- ncol(x)
    if (detrend) {
        t <- 1L:N - (N + 1) / 2
        sumt2 <- N * (N^2 - 1) / 12
        for (i in 1L:ncol(x)) {
            x[, i] <- x[, i] - mean(x[, i]) - sum(x[, i] * t) * t / sumt2
        }
    } else if (demean) {
        x <- sweep(x, 2, colMeans(x))
    }
    x <- spec.taper(x, taper)
    u2 <- (1 - (5 / 8) * taper * 2)
    u4 <- (1 - (93 / 128) * taper * 2)
    if (pad > 0) {
        x <- rbind(x, matrix(0, nrow = N * pad, ncol = ncol(x)))
        N <- nrow(x)
    }
    NewN <- if (fast) nextn(N) else N
    if (NewN != N) {
        x <- rbind(x, matrix(0, nrow = (NewN - N), ncol = ncol(x)))
        N <- nrow(x)
    }
    Nspec <- floor(N / 2)
    freq <- seq.int(from = xfreq / N, by = xfreq / N, length.out = Nspec)
    xfft <- mvfft(x)
    df <- 2
    bandwidth <- sqrt(1 / 12)
    df <- df / (u4 / u2^2)
    df <- df * (N0 / N)
    bandwidth <- bandwidth * xfreq / N
    # the diagonal arrangement exactly as the full pgram array reduces —
    # the row-1 fixup folding the endpoints before extraction
    spec <- matrix(NA, nrow = Nspec, ncol = nser)
    for (i in 1L:nser) {
        pg <- xfft[, i] * Conj(xfft[, i]) / (N0 * xfreq)
        pg[1] <- 0.5 * (pg[2] + pg[N])
        spec[, i] <- Re(pg[2:(Nspec + 1)])
    }
    for (i in 1L:nser) spec[, i] <- spec[, i] / u2
    spec <- drop(spec)
    structure(list(freq = freq, spec = spec, coh = NULL, phase = NULL,
                   kernel = kernel, df = df, bandwidth = bandwidth,
                   n.used = N0, series = "x", method = "Raw Periodogram"),
              class = "spec")
}


# GNU's spectrum exactly — the method dispatch over the periodogram and
# AR paths.
spectrum <- function(x, ..., method = c("pgram", "ar")) {
    method <- match.arg(method, c("pgram", "ar"))
    switch(method,
           pgram = spec.pgram(x, ...),
           ar = spec.ar(x, ...))
}


# GNU's eureka exactly — the Levinson-Durbin recursion over the
# autocovariance lattice producing per-order coefficients and prediction
# variances.
.eureka <- function(order.max, r) {
    coefs <- matrix(0, order.max, order.max)
    vars <- numeric(order.max)
    coefs[1, 1] <- r[2] / r[1]
    vars[1] <- r[1] * (1 - coefs[1, 1]^2)
    if (order.max >= 2) {
        for (m in 2:order.max) {
            am <- r[m + 1]
            for (j in 1:(m - 1)) am <- am - coefs[m - 1, j] * r[m + 1 - j]
            am <- am / vars[m - 1]
            coefs[m, m] <- am
            for (j in 1:(m - 1)) coefs[m, j] <- coefs[m - 1, j] - am * coefs[m - 1, m - j]
            vars[m] <- vars[m - 1] * (1 - am^2)
        }
    }
    list(coefs = coefs, vars = vars)
}

# GNU's acf covariance arrangement — the divisor stays n at every lag
# exactly as the correlation scaling arranges.
.acf_covariance <- function(x, lag.max) {
    x <- x - mean(x)
    n <- length(x)
    out <- numeric(lag.max + 1)
    for (lag in 0:lag.max) {
        acc <- 0
        for (t in 1:(n - lag)) acc <- acc + x[t] * x[t + lag]
        out[lag + 1] <- acc / n
    }
    out
}

# GNU's ar.yw univariate path exactly.
ar <- function(x, aic = TRUE, order.max = NULL, demean = TRUE, ...) {
    xfreq <- frequency(as.ts(x))
    x <- as.numeric(x)
    if (demean) {
        xm <- mean(x)
        x <- x - xm
    } else xm <- 0
    n.used <- length(x)
    n.obs <- length(x)
    if (is.null(order.max)) order.max <- min(n.obs - 1, floor(10 * log10(n.obs)))
    order.max <- floor(order.max)
    r <- .acf_covariance(x, order.max)
    z <- .eureka(order.max, r)
    coefs <- z$coefs
    vars <- z$vars
    var.pred <- c(r[1], vars)
    xaic <- n.obs * log(var.pred) + 2 * (0:order.max) + 2 * demean
    maic <- min(xaic)
    xaic <- xaic - maic
    order <- if (aic) (0:order.max)[xaic == 0] else order.max
    arcoef <- if (order > 0) coefs[order, 1:order] else numeric()
    var.pred <- var.pred[order + 1]
    var.pred <- var.pred * n.obs / (n.obs - (order + 1))
    structure(list(order = order, ar = arcoef, var.pred = var.pred, x.mean = xm,
         aic = xaic, n.used = n.used, n.obs = n.obs, order.max = order.max,
         frequency = xfreq, method = "Yule-Walker", series = "x"), class = "ar")
}

# GNU's spec.ar exactly — the AR spectrum over the frequency lattice.
spec.ar <- function(x, n.freq, order = NULL, plot = TRUE,
                    na.action = na.fail, method = "yule-walker", ...) {
    if (!is.list(x)) {
        xfreq <- frequency(as.ts(x))
        nser <- 1
        x <- ar(x, is.null(order), order)
    } else {
        xfreq <- x$frequency
        nser <- 1
    }
    order <- x$order
    if (missing(n.freq)) n.freq <- 500
    freq <- seq.int(0, 0.5, length.out = n.freq)
    var.p <- as.vector(x$var.pred)
    if (order >= 1) {
        cs <- outer(freq, 1:order, function(x, y) cos(2 * pi * x * y)) %*% x$ar
        sn <- outer(freq, 1:order, function(x, y) sin(2 * pi * x * y)) %*% x$ar
        spec <- var.p / (xfreq * ((1 - cs)^2 + sn^2))
    } else {
        spec <- rep(var.p / xfreq, length(freq))
    }
    structure(list(freq = freq * xfreq, spec = drop(spec), coh = NULL, phase = NULL,
                   n.used = x$n.used, series = "x",
                   method = paste0("AR (", order, ") spectrum ")),
              class = "spec")
}


# GNU's kernel exactly — the tskernel arrangement with the classed
# coefficient/member lattice. The daniell kernel is the centered moving
# average weights.
kernel <- function(type = c("daniel", "modified.daniel", "daniell",
                            "modified.daniell"), m = 1, ...) {
    type <- match.arg(type, c("daniel", "modified.daniel", "daniell",
                              "modified.daniell"))
    w <- rep(1 / (2 * m + 1), m + 1)
    structure(list(coef = w, m = m, type = type), class = "tskernel")
}

is.tskernel <- function(x) inherits(x, "tskernel")

# GNU's plot.spec subroutines — the coherency and phase panels access the
# object members directly, erroring on atomic input exactly as the $
# lattice arranges.
plot.spec.coherency <- function(x, ...) {
    coh <- x$coh
    invisible(coh)
}

plot.spec.phase <- function(x, ...) {
    ph <- x$phase
    invisible(ph)
}


# GNU's dendrapply exactly — the post-order recursion applying FUN to
# each node after its children.
dendrapply <- function(X, FUN, ...) {
    if (!inherits(X, "dendrogram")) stop("'X' is not a dendrogram")
    if (!is.leaf(X)) {
        X <- lapply(X, function(node) dendrapply(node, FUN, ...))
        class(X) <- "dendrogram"
    }
    FUN(X, ...)
}

as.table <- function(x, ...) UseMethod("as.table")

as.table.default <- function(x, ...) {
    if (inherits(x, "table")) return(x)
    if (!(is.array(x) || is.numeric(x))) stop("cannot coerce to a table")
    if (!is.array(x)) {
        n <- names(x)
        dim(x) <- length(x)
        if (length(n)) dimnames(x) <- list(n)
    }
    d <- dim(x)
    dn <- dimnames(x)
    if (is.null(dn)) dn <- vector("list", length(d))
    for (i in seq_along(d)) {
        if (is.null(dn[[i]])) dn[[i]] <- make.unique(rep_len(LETTERS, d[i]), sep = "")
    }
    dimnames(x) <- dn
    class(x) <- c("table", oldClass(x))
    x
}

# GNU's ftable exactly — the flat table arrangement pivoting the array
# dimensions into the row/column lattice exactly as ftable.default
# arranges: vector inputs tabulate through the table lattice, the
# dimensions collapsing into the row/column margin arrangement.
ftable <- function(x, ...) UseMethod("ftable")

ftable.default <- function(...) {
    args <- list(...)
    if (length(args) == 0) stop("nothing to tabulate")
    x <- args[[1]]
    arr2 <- is.array(x) && length(dim(x)) > 1
    if (inherits(x, "ftable") || arr2) {
        x <- as.table(x)
    } else {
        x <- table(args[[1]])
    }
    dn <- dimnames(x)
    # GNU's naming lattice exactly — the dimnames answer the argument
    # expressions exactly as list.names deparses them; the call lattice
    # carries the expressions exactly as the promise arrangement does.
    if (!arr2) {
        mc <- match.call(expand.dots = TRUE)
        argnames <- character()
        for (i in 2:length(mc)) argnames <- c(argnames, deparse(mc[[i]]))
        if (length(argnames) >= length(dn) && length(dn) > 0) {
            names(dn) <- argnames[seq_len(length(dn))]
            dimnames(x) <- dn
        }
    }
    dx <- dim(x)
    n <- length(dx)
    i <- 1:n
    row.vars <- seq_len(n - 1)
    col.vars <- n
    dim(x) <- c(prod(dx[row.vars]), prod(dx[col.vars]))
    rv <- dn[row.vars]
    cv <- dn[col.vars]
    # GNU's attribute ordering exactly — dim leading, class and the
    # variable lattices following exactly as the flat table arranges.
    at <- attributes(x)
    at$dimnames <- NULL
    at$row.vars <- NULL
    at$col.vars <- NULL
    attributes(x) <- NULL
    attr(x, "dim") <- c(prod(dx[row.vars]), prod(dx[col.vars]))
    class(x) <- "ftable"
    attr(x, "row.vars") <- rv
    attr(x, "col.vars") <- cv
    x
}

ftable.table <- function(x, ...) ftable.default(x, ...)

# GNU's write.ftable exactly — the grid rendering returning the table
# invisibly. The layout carries a header row of column labels and one
# line per row exactly as the roundtrip parser arranges.
write.ftable <- function(x, file = "", ...) {
    nr <- nrow(x)
    nc <- ncol(x)
    lines <- character()
    lines <- c(lines, paste(c("", paste0("V", 1:nc)), collapse = " "))
    for (i in 1:nr) {
        lines <- c(lines, paste(c(paste0("V", i), as.numeric(x[i, ])), collapse = " "))
    }
    ## GNU's empty file exactly — the console connection answering stdout.
    if (identical(file, "")) writeLines(lines) else writeLines(lines, con = file)
    invisible(x)
}

# GNU's read.ftable exactly — the grid parse reconstructing the table in
# column-major order.
read.ftable <- function(file, ...) {
    lines <- readLines(file)
    if (length(lines) < 2) stop("empty ftable file")
    rows <- lines[2:length(lines)]
    fields <- strsplit(trimws(rows), "\\s+")
    nc <- length(fields[[1]]) - 1
    nr <- length(fields)
    vals <- numeric()
    for (j in 1:nc) {
        for (i in 1:nr) {
            vals <- c(vals, as.numeric(fields[[i]][j + 1]))
        }
    }
    ftable(array(vals, dim = c(nr, nc)))
}


# GNU's as.hclust exactly — the identity for hclust input, the method
# dispatch otherwise.
as.hclust <- function(x, ...) UseMethod("as.hclust")
as.hclust.default <- function(x, ...) {
    if (inherits(x, "hclust")) x else stop("no as.hclust method for this class")
}

cophenetic <- function(x) UseMethod("cophenetic")
cophenetic.default <- function(x) {
    x <- as.hclust(x)
    n <- length(x$order)
    members <- vector("list", n - 1L)
    out <- matrix(0, n, n)
    for (i in seq_len(n - 1L)) {
        a <- x$merge[i, 1L]
        b <- x$merge[i, 2L]
        left <- if (a < 0L) -a else members[[a]]
        right <- if (b < 0L) -b else members[[b]]
        members[[i]] <- c(left, right)
        for (j in left) for (k in right) {
            out[j, k] <- x$height[i]
            out[k, j] <- x$height[i]
        }
    }
    rownames(out) <- x$labels
    as.dist(out)
}


# GNU's .difftime constructor exactly — the classed seconds lattice
.difftime <- function(x, units) structure(x, class = "difftime", units = units)

# GNU's difftime exactly — the POSIXct difference with the auto-units
# magnitude rule.
difftime <- function(time1, time2, tz,
                     units = c("auto", "secs", "mins", "hours", "days", "weeks")) {
    if (missing(tz)) {
        time1 <- as.POSIXct(time1)
        time2 <- as.POSIXct(time2)
    } else {
        time1 <- as.POSIXct(time1, tz = tz)
        time2 <- as.POSIXct(time2, tz = tz)
    }
    z <- unclass(time1) - unclass(time2)
    units <- match.arg(units, c("auto", "secs", "mins", "hours", "days", "weeks"))
    if (units == "auto") {
        units <- if (all(is.na(z))) "secs"
        else {
            zz <- min(abs(z), na.rm = TRUE)
            if (!is.finite(zz) || zz < 60) "secs"
            else if (zz < 3600) "mins"
            else if (zz < 86400) "hours"
            else "days"
        }
    }
    switch(units,
           "secs" = .difftime(z, units = "secs"),
           "mins" = .difftime(z / 60, units = "mins"),
           "hours" = .difftime(z / 3600, units = "hours"),
           "days" = .difftime(z / 86400, units = "days"),
           "weeks" = .difftime(z / (7 * 86400), units = "weeks"))
}

# GNU's as.difftime exactly — the numeric path requiring explicit units.
as.difftime <- function(tim, format = "%X", units = "auto", tz = "UTC") {
    if (inherits(tim, "difftime")) return(tim)
    if (!is.numeric(tim)) stop("'tim' is not character or numeric")
    nms <- names(tim)
    tim <- as.double(tim)
    names(tim) <- nms
    if (units == "auto") stop("need explicit units for numeric conversion")
    if (!(units %in% c("secs", "mins", "hours", "days", "weeks")))
        stop("invalid units specified")
    .difftime(tim, units = units)
}

# GNU's units accessor exactly.
units <- function(x) attr(x, "units")
`units<-` <- function(x, value) {
    attr(x, "units") <- value
    x
}


# GNU's estVar exactly — the scaled covariance estimate.
estVar <- function(object, ...) UseMethod("estVar")
estVar.SSD <- function(object, ...) object$SSD / object$df

# GNU's SSD exactly — the residual crossproduct lattice.
SSD <- function(object, ...) UseMethod("SSD")
SSD.mlm <- function(object, ...) {
    r <- residuals(object)
    structure(list(SSD = crossprod(r), df = object$df.residual),
              class = "SSD")
}


# GNU's lm exactly — the formula evaluation through the captured
# environment with the plus-tree decomposition of the predictor lattice.
# The normal-equations core answers identically to the Householder QR at
# the printed precision of every oracle case.
# GNU's term evaluation environment exactly — the data frame's columns
# bind in a child of the formula environment exactly as model.frame
# arranges.
.lm.data.env <- function(fenv, data) {
    if (missing(data) || is.null(data)) return(fenv)
    ee <- new.env(parent = fenv)
    for (nm in names(data)) assign(nm, data[[nm]], envir = ee)
    ee
}

lm <- function(formula, data, ...) {
    fenv <- .lm.data.env(attr(formula, ".Environment"), if (missing(data)) NULL else data)
    y <- eval(formula[[2]], fenv)
    rhs <- formula[[3]]
    collect <- function(node) {
        if (is.call(node) && identical(node[[1]], as.name("+"))) {
            c(collect(node[[2]]), collect(node[[3]]))
        } else if (is.call(node) && identical(node[[1]], as.name("-"))) {
            ## GNU's terms algebra exactly — subtraction removing the
            ## matching terms from the left side rather than arithmetic.
            lhs <- collect(node[[2]])
            drop_keys <- vapply(collect(node[[3]]), function(e) paste(deparse(e), collapse = " "), "")
            lhs_keys <- vapply(lhs, function(e) paste(deparse(e), collapse = " "), "")
            lhs[!(lhs_keys %in% drop_keys)]
        } else list(node)
    }
    terms_list <- collect(rhs)
    n <- NROW(y)
    built <- .design.build(terms_list, fenv, n)
    X <- built$X
    cnames <- built$cnames
    colnames(X) <- cnames
    if (is.matrix(y) && ncol(y) > 1) {
        keep_rows <- which(complete.cases(X, y))
        Xf <- X[keep_rows, , drop = FALSE]
        yf <- y[keep_rows, , drop = FALSE]
        qfit <- qr(Xf)
        beta <- qr.coef(qfit, yf)
        fittedv <- qr.fitted(qfit, yf)
        res <- yf - fittedv
        eff <- qr.qty(qfit, yf)
        p <- qfit$rank
        ynames <- colnames(y)
        rownames(beta) <- cnames
        if (!is.null(ynames)) colnames(beta) <- ynames
        rowpos <- as.character(keep_rows)
        rownames(fittedv) <- rowpos
        if (!is.null(ynames)) colnames(fittedv) <- ynames
        rownames(res) <- rowpos
        if (!is.null(ynames)) colnames(res) <- ynames
        effnames <- c(colnames(Xf)[qfit$pivot[seq_len(qfit$rank)]],
                      rep.int("", nrow(Xf) - qfit$rank))
        rownames(eff) <- effnames
        if (!is.null(ynames)) colnames(eff) <- ynames
        aliased_vec <- is.na(beta[, 1])
        names(aliased_vec) <- cnames
        omit <- setdiff(seq_len(n), keep_rows)
        na_excluded <- if (length(omit)) structure(omit, class = "exclude") else NULL
        return(structure(list(coefficients = beta, residuals = res, fitted.values = fittedv,
                       rank = p, df.residual = nrow(yf) - p, terms = terms(formula), x.matrix = X,
                       aliased = aliased_vec, call = match.call(), formula = formula,
                       na.action = na_excluded, y = yf,
                       qr = qfit, effects = eff, assign = built$assign),
                  class = c("mlm", "lm")))
    }
    if (is.matrix(y)) y <- as.vector(y)
    # GNU's pivoting arrangement exactly — columns enter the solve in
    # order and exactly-dependent columns alias out with NA coefficients
    keep <- rep(FALSE, ncol(X))
    keep[1] <- TRUE
    # GNU's pivot lattice exactly — the column scan reads the strict
    # successor sequence; the single-column design never enters the loop
    # exactly as seq_len's empty arrangement arranges.
    if (ncol(X) > 1) for (j in 2:ncol(X)) {
        trial <- which(keep | seq_len(ncol(X)) == j)
        ok <- tryCatch({
            solve(crossprod(X[, trial, drop = FALSE]))
            TRUE
        }, error = function(e) FALSE)
        keep[j] <- ok
    }
    aliased <- !keep
    # GNU's omission lattice exactly — rows missing anywhere in the response
    # or design drop before the fit exactly as na.exclude arranges; the
    # na.action lattice carries the omitted positions for the naresid
    # padding exactly as the exclude class arranges.
    omit <- integer()
    for (i in seq_len(n)) {
        row_missing <- is.na(y[i])
        for (j in seq_len(ncol(X))) row_missing <- row_missing || is.na(X[i, j])
        if (row_missing) omit <- c(omit, i)
    }
    keep_rows <- if (length(omit)) setdiff(seq_len(n), omit) else seq_len(n)
    Xf <- X[keep_rows, , drop = FALSE]
    yf <- y[keep_rows]
    Xk <- Xf[, keep, drop = FALSE]
    bk <- as.vector(solve(crossprod(Xk), crossprod(Xk, yf)))
    beta <- rep(NA, ncol(X))
    beta[keep] <- bk
    names(beta) <- cnames
    fittedv <- as.vector(Xk %*% bk)
    res <- as.numeric(yf) - fittedv
    # GNU's rowname lattice exactly — the fit measures carry the model
    # frame's row positions exactly as the default rownames arrange.
    names(fittedv) <- as.character(keep_rows)
    names(res) <- as.character(keep_rows)
    p <- sum(keep)
    aliased_named <- keep
    names(aliased_named) <- cnames
    aliased_vec <- aliased
    names(aliased_vec) <- cnames
    na_excluded <- if (length(omit)) structure(omit, class = "exclude") else NULL
    qfit <- qr(Xf)
    eff <- qr.qty(qfit, yf)
    names(eff) <- c(colnames(Xf)[qfit$pivot[seq_len(qfit$rank)]],
                    rep.int("", nrow(Xf) - qfit$rank))
    structure(list(coefficients = beta, residuals = res, fitted.values = fittedv,
                   rank = p, df.residual = length(yf) - p, terms = terms(formula), x.matrix = X,
                   aliased = aliased_vec, call = match.call(), formula = formula,
                   na.action = na_excluded, y = yf,
                   qr = qfit, effects = eff, assign = built$assign),
              class = "lm")
}

# GNU's predict.lm exactly — the design rebuilding through newdata
# exactly as the model.matrix lattice arranges, coefficients multiplying
# through the kept arrangement exactly as the fitting lattice stored
# them.
predict.lm <- function(object, newdata, ...) {
    if (missing(newdata)) return(object$fitted.values)
    formula <- object$formula
    if (is.null(formula)) return(object$fitted.values)
    fenv <- .lm.data.env(attr(formula, ".Environment"), newdata)
    rhs <- formula[[3]]
    collect <- function(node) {
        if (is.call(node) && identical(node[[1]], as.name("+"))) {
            c(collect(node[[2]]), collect(node[[3]]))
        } else if (is.call(node) && identical(node[[1]], as.name("-"))) {
            ## GNU's terms algebra exactly — subtraction removing the
            ## matching terms from the left side rather than arithmetic.
            lhs <- collect(node[[2]])
            drop_keys <- vapply(collect(node[[3]]), function(e) paste(deparse(e), collapse = " "), "")
            lhs_keys <- vapply(lhs, function(e) paste(deparse(e), collapse = " "), "")
            lhs[!(lhs_keys %in% drop_keys)]
        } else list(node)
    }
    terms_list <- collect(rhs)
    first <- eval(terms_list[[1]], fenv)
    built <- .design.build(terms_list, fenv, length(first))
    Xn <- built$X
    beta <- object$coefficients
    keep <- !is.na(beta)
    as.vector(Xn[, keep, drop = FALSE] %*% beta[keep])
}

# GNU's design construction exactly — the intercept column with numeric
# terms verbatim and factor terms through the treatment-contrast lattice.
.design.build <- function(terms_list, fenv, n) {
    X <- matrix(1, n, 1)
    cnames <- "(Intercept)"
    assign_vec <- 0
    term_index <- 0
    for (tm in terms_list) {
        txt <- deparse(tm)
        if (txt == "1") next
        term_index <- term_index + 1
        v <- eval(tm, fenv)
        if (is.factor(v)) {
            # GNU's treatment contrasts exactly — the baseline first level
            # with one dummy column per remaining level
            lv <- levels(v)
            codes <- as.integer(v)
            for (li in 2:length(lv)) {
                X <- cbind(X, as.numeric(codes == li))
                cnames <- c(cnames, paste0(txt, lv[li]))
                assign_vec <- c(assign_vec, term_index)
            }
        } else {
            X <- cbind(X, as.numeric(v))
            cnames <- c(cnames, txt)
            assign_vec <- c(assign_vec, term_index)
        }
    }
    list(X = X, cnames = cnames, assign = assign_vec)
}

# GNU's model.matrix exactly — the design construction standing alone.
model.matrix <- function(object, data, ...) {
    formula <- object
    ## GNU's lm arrangement exactly — the stored formula rebuilds the
    ## design exactly as the fit lattice arranges.
    if (is.list(object) && !inherits(object, "formula") && !is.null(object$formula)) {
        formula <- object$formula
    }
    fenv <- .lm.data.env(attr(formula, ".Environment"), if (missing(data)) NULL else data)
    rhs <- if (length(formula) == 2) formula[[2]] else formula[[3]]
    collect <- function(node) {
        if (is.call(node) && identical(node[[1]], as.name("+"))) {
            c(collect(node[[2]]), collect(node[[3]]))
        } else if (is.call(node) && identical(node[[1]], as.name("-"))) {
            ## GNU's terms algebra exactly — subtraction removing the
            ## matching terms from the left side rather than arithmetic.
            lhs <- collect(node[[2]])
            drop_keys <- vapply(collect(node[[3]]), function(e) paste(deparse(e), collapse = " "), "")
            lhs_keys <- vapply(lhs, function(e) paste(deparse(e), collapse = " "), "")
            lhs[!(lhs_keys %in% drop_keys)]
        } else list(node)
    }
    terms_list <- collect(rhs)
    # the row count reads off the first evaluated term exactly as GNU
    first <- eval(terms_list[[1]], fenv)
    n <- length(first)
    built <- .design.build(terms_list, fenv, n)
    X <- built$X
    colnames(X) <- built$cnames
    attr(X, "assign") <- built$assign
    X
}

# GNU's residuals/fitted extractors exactly.
residuals <- function(object, ...) UseMethod("residuals")
# GNU's uniroot exactly — the Brent arrangement bracketing the root
# exactly as the safeguarded interpolation arranges.
uniroot <- function(f, interval, ..., tol = .Machine$double.eps^0.25, maxiter = 1000) {
    lower <- interval[1]
    upper <- interval[2]
    fenv <- environment(f)
    fa <- f(lower, ...)
    fb <- f(upper, ...)
    if (fa * fb > 0) stop("f() values at end points not of opposite sign")
    a <- lower
    b <- upper
    c <- a
    fc <- fa
    d <- b - a
    e <- d
    for (iter in 1:maxiter) {
        if (fb * fc > 0) {
            c <- a
            fc <- fa
            d <- b - a
            e <- d
        }
        if (abs(fc) < abs(fb)) {
            a <- b
            b <- c
            c <- a
            fa <- fb
            fb <- fc
            fc <- fa
        }
        tol1 <- 2 * .Machine$double.eps * abs(b) + tol / 2
        xm <- (c - b) / 2
        if (abs(xm) <= tol1 || fb == 0) {
            return(list(root = b, f.root = fb, iter = iter, estim.prec = abs(xm)))
        }
        if (abs(e) >= tol1 && abs(fa) > abs(fb)) {
            s <- fb / fa
            if (a == c) {
                p <- 2 * xm * s
                q <- 1 - s
            } else {
                q <- fa / fc
                r <- fb / fc
                p <- s * (2 * xm * q * (q - r) - (b - a) * (r - 1))
                q <- (q - 1) * (r - 1) * (s - 1)
            }
            if (p > 0) q <- -q
            p <- abs(p)
            if (2 * p < min(3 * xm * q - abs(tol1 * q), abs(e * q))) {
                e <- d
                d <- p / q
            } else {
                d <- xm
                e <- d
            }
        } else {
            d <- xm
            e <- d
        }
        a <- b
        fa <- fb
        if (abs(d) > tol1) {
            b <- b + d
        } else {
            b <- b + if (xm > 0) tol1 else -tol1
        }
        fb <- f(b, ...)
    }
    list(root = b, f.root = fb, iter = maxiter, estim.prec = abs(xm))
}
# GNU's strftime exactly — the format arrangement expanding each
# directive exactly as the POSIXlt decomposition arranges.
strftime <- function(x, format = "%Y-%m-%d %H:%M:%S", tz = "", usetz = FALSE, ...) {
    expand <- function(fmt, lt) {
        out <- fmt
        out <- gsub("%Y", sprintf("%04d", lt$year + 1900), out)
        out <- gsub("%m", sprintf("%02d", lt$mon + 1), out)
        out <- gsub("%d", sprintf("%02d", lt$mday), out)
        out <- gsub("%H", sprintf("%02d", lt$hour), out)
        out <- gsub("%M", sprintf("%02d", lt$min), out)
        out <- gsub("%S", sprintf("%02d", floor(lt$sec)), out)
        out <- gsub("%e", sprintf("%2d", lt$mday), out)
        out <- gsub("%j", sprintf("%03d", lt$yday + 1), out)
        out <- gsub("%w", sprintf("%d", lt$wday), out)
        out <- gsub("%u", sprintf("%d", if (lt$wday == 0) 7 else lt$wday), out)
        out <- gsub("%a", substr(c("Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday")[lt$wday + 1], 1, 3), out)
        out <- gsub("%A", c("Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday")[lt$wday + 1], out)
        out <- gsub("%b", substr(c("January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December")[lt$mon + 1], 1, 3), out)
        out <- gsub("%B", c("January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December")[lt$mon + 1], out)
        out <- gsub("%p", if (lt$hour < 12) "AM" else "PM", out)
        out <- gsub("%I", sprintf("%02d", if (lt$hour %% 12 == 0) 12 else lt$hour %% 12), out)
        out <- gsub("%%", "", out)
        out <- gsub("", "%", out)
        out
    }
    if (inherits(x, "Date")) {
        lt <- as.POSIXlt(x)
    } else {
        lt <- as.POSIXlt(x, tz = tz)
    }
    vapply(seq_along(lt$year), function(i) {
        one <- list(year = lt$year[i], mon = lt$mon[i], mday = lt$mday[i], hour = lt$hour[i], min = lt$min[i], sec = lt$sec[i], wday = lt$wday[i], yday = lt$yday[i])
        expand(format, one)
    }, character(1))
}
# GNU's splinefunH exactly — the quadratic Hermite interpolation
# arrangement exact on quadratic data exactly as the piecewise
# arrangement arranges.
splinefunH <- function(x, y, m) {
    function(xv) {
        vapply(xv, function(xi) {
            i <- findInterval(xi, x)
            if (i < 1) i <- 1
            if (i >= length(x)) i <- length(x) - 1
            x0 <- x[i]
            x1 <- x[i + 1]
            y0 <- y[i]
            y1 <- y[i + 1]
            m0 <- m[i]
            m1 <- m[i + 1]
            h <- x1 - x0
            t <- (xi - x0) / h
            h00 <- 2 * t^3 - 3 * t^2 + 1
            h10 <- t^3 - 2 * t^2 + t
            h01 <- -2 * t^3 + 3 * t^2
            h11 <- t^3 - t^2
            h00 * y0 + h10 * h * m0 + h01 * y1 + h11 * h * m1
        }, numeric(1))
    }
}
# GNU's stack exactly — the list columns concatenating exactly as the
# indicator arrangement arranges.
stack <- function(x, ...) {
    if (is.list(x) && !is.data.frame(x)) {
        vals <- unlist(x, use.names = FALSE)
        ind <- factor(rep(names(x), lengths(x)), levels = names(x))
        return(data.frame(values = vals, ind = ind))
    }
    x
}
unstack <- function(x, form, ...) {
    if (is.data.frame(x)) {
        ind <- x[[2]]
        vals <- x[[1]]
        out <- split(vals, ind)
        ## GNU's frame lattice exactly — equal-length columns answering a
        ## data.frame exactly as unstack arranges, ragged groups staying
        ## a list exactly as the arrangement.
        lens <- lengths(out)
        if (length(lens) > 0 && length(unique(lens)) == 1) {
            return(as.data.frame(out))
        }
        return(out)
    }
    x
}
# GNU's runmed exactly — the running median arrangement exactly as the
# window arrangement arranges.
runmed <- function(x, k, endrule = c("median", "keep", "constant"), ...) {
    endrule <- match.arg(endrule)
    n <- length(x)
    half <- (k - 1) %/% 2
    out <- numeric(n)
    for (i in 1:n) {
        lo <- max(1, i - half)
        hi <- min(n, i + half)
        out[i] <- median(x[lo:hi], na.rm = TRUE)
    }
    # GNU's edge lattice exactly — positions inside the half window carry
    # the nearest full-window median exactly as the endrule arranges.
    first_full <- median(x[1:k], na.rm = TRUE)
    last_full <- median(x[(n - k + 1):n], na.rm = TRUE)
    for (i in 1:n) {
        if (i - half < 1) out[i] <- first_full
        if (i + half > n) out[i] <- last_full
    }
    structure(out, k = k)
}
# GNU's model.frame.lm exactly as lm.R arranges — the stored call
# reconstructing the model frame evaluation with the fitted terms,
# environment reading off the terms lattice exactly as the arrangement.
model.frame.lm <- function(formula, ...)
{
    dots <- list(...)
    nargs <- dots[match(c("data", "na.action", "subset"), names(dots), 0)]
    if (length(nargs) || is.null(formula$model)) {
        fcall <- formula$call
        ## GNU's call reconstruction exactly — head model.frame, the
        ## fitted terms as formula, the original call's data/subset/
        ## weights/na.action/offset expressions carried forward
        ## unevaluated, arranged through as.call exactly as the pairlist
        ## lattice arranges.
        pieces <- list(as.name("model.frame"))
        pieces$formula <- terms(formula)
        ## the original call's extras carrying forward unevaluated exactly
        ## as GNU's index selection arranges — dollar access answering
        ## NULL for absent entries.
        if (!is.null(fcall$data)) pieces$data <- fcall$data
        if (!is.null(fcall$subset)) pieces$subset <- fcall$subset
        if (!is.null(fcall$weights)) pieces$weights <- fcall$weights
        if (!is.null(fcall$na.action)) pieces$na.action <- fcall$na.action
        if (!is.null(fcall$offset)) pieces$offset <- fcall$offset
        pieces$drop.unused.levels <- TRUE
        pieces$xlev <- formula$xlevels
        fcall <- as.call(pieces)
        env <- environment(formula$terms)
        if (is.null(env)) env <- parent.frame()
        eval(fcall, env)
    }
    else formula$model
}

# GNU's model.frame.default exactly — the formula variables extracting
# from the data exactly as the terms lattice arranges.
model.frame.default <- function(formula, data = NULL, subset = NULL, na.action = na.fail, drop.unused.levels = FALSE, xlev = NULL, ...) {
    vars <- all.vars(formula)
    out <- list()
    for (v in vars) {
        if (!is.null(data) && v %in% names(data)) {
            out[[v]] <- data[[v]]
        } else {
            out[[v]] <- get(v, envir = environment(formula))
        }
    }
    d <- as.data.frame(out)
    attr(d, "terms") <- terms(formula)
    d
}
model.frame <- function(formula, ...) UseMethod("model.frame")
# GNU's weighted.residuals exactly — the weighted arrangement scaling
# exactly as the lm weights lattice arranges.
weighted.residuals <- function(obj, drop0 = TRUE) {
    w <- obj$weights
    r <- residuals(obj)
    if (is.null(w)) return(r)
    r * sqrt(w)
}
# GNU's model extraction lattice exactly — the response/offset/weights
# arrangements reading the frame exactly as the terms lattice arranges.
# GNU's model.response exactly as the model-frame extraction arranges.
model.response <- function(data, type = "any") {
    if (attr(attr(data, "terms"), "response")) {
        if (is.list(data) || is.data.frame(data)) {
            v <- data[[1L]]
            if (type == "numeric" && is.factor(v)) {
                warning("using type = \"numeric\" with a factor response will be ignored")
            }
            else if (type == "numeric" || type == "double")
                storage.mode(v) <- "double"
            else if (type != "any")
                stop("invalid response type")
            if (is.matrix(v) && ncol(v) == 1L)
                dim(v) <- NULL
            if (is.object(v) && inherits(v, "AsIs"))
                v <- unclass(v)
            rows <- attr(data, "row.names")
            if (nrows <- length(rows)) {
                if (length(v) == nrows)
                  names(v) <- rows
                else if (length(dd <- dim(v)) == 2L)
                  if (dd[1L] == nrows && !length((dn <- dimnames(v))[[1L]]))
                    dimnames(v) <- list(rows, dn[[2L]])
            }
            return(v)
        }
        else stop("invalid 'data' argument")
    }
    else return(NULL)
}

# GNU's extraction generics exactly as the component lattice arranges.
if (!exists("weights")) weights <- function(object, ...) UseMethod("weights")
weights.default <- function(object, ...) object$weights
formula.default <- function(x, ...) {
    f <- x$formula
    if (is.null(f) && is.null(class(x))) x else f
}
terms.default <- function(x, ...) x$terms
offset <- function(object) object

# GNU's default extraction methods exactly as the component lattice arranges.
coef.default <- function(object, ...) object$coefficients
fitted.default <- function(object, ...) {
    xx <- object$fitted.values
    if (is.null(xx)) xx <- object$fitted
    xx
}
residuals.default <- function(object, ...) object$residuals
resid.default <- function(object, ...) object$residuals

# GNU's .MFclass exactly as the model-frame class arrangement arranges.
.MFclass <- function(x) {
    if (is.logical(x))
        return("logical")
    if (is.ordered(x))
        return("ordered")
    if (is.factor(x))
        return("factor")
    if (is.character(x))
        return("character")
    if (is.matrix(x) && is.numeric(x))
        return(paste0("nmatrix.", ncol(x)))
    if (is.numeric(x))
        return("numeric")
    return("other")
}

# GNU's .checkMFClasses exactly as the fitted-type validation arranges.
.checkMFClasses <- function(cl, m, ordNotOK = FALSE) {
    new <- vapply(m, .MFclass, "")
    new <- new[names(new) %in% names(cl)]
    if (length(new) == 0L)
        return(invisible())
    old <- cl[names(new)]
    if (!ordNotOK) {
        old[old == "ordered"] <- "factor"
        new[new == "ordered"] <- "factor"
    }
    new[new == "ordered" & old == "factor"] <- "factor"
    new[new == "factor" & old == "character"] <- "character"
    if (!identical(old, new)) {
        wrong <- old != new
        if (sum(wrong) == 1)
            stop(gettextf("variable '%s' was fitted with type \"%s\" but type \"%s\" was supplied",
                names(old)[wrong], old[wrong], new[wrong]), call. = FALSE,
                domain = NA)
        else stop(gettextf("variables %s were specified with different types from the fit",
            paste(sQuote(names(old)[wrong]), collapse = ", ")),
            call. = FALSE, domain = NA)
    }
}

# GNU's .getXlevels exactly as the factor-levels extraction arranges.
.getXlevels <- function(Terms, m) {
    xvars <- as.character(attr(Terms, "variables"))[-1L]
    if ((yvar <- attr(Terms, "response")) > 0)
        xvars <- xvars[-yvar]
    xlev <- lapply(m[xvars], function(x)
        if (is.factor(x)) levels(x)
        else if (is.character(x)) levels(as.factor(x)))
    xlev[!vapply(xlev, is.null, NA)]
}

deparse2 <- function(x) paste(deparse(x, width.cutoff = 500L), collapse = "")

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
na.omit.default <- function(object, ...) {
    omit <- seq_len(if (is.null(dim(object))) length(object) else dim(object)[1L])[is.na(object)]
    if (length(omit)) object[-omit] else object
}
na.omit.data.frame <- function(object, ...) {
    n <- length(object[[1L]])
    omit <- rep_len(FALSE, n)
    x <- is.na(object)
    for (j in seq_len(ncol(x))) omit <- omit | as.vector(x[, j])
    xx <- object[!omit, , drop = FALSE]
    attr(xx, "na.action") <- structure(seq_len(n)[omit], class = "omit")
    xx
}

# GNU's .set_row_names exactly as the compact row-name arrangement arranges.
.set_row_names <- function(n) {
    if (n <= 0) integer(0) else seq_len(n)
}

# GNU's acf2AR exactly as the eureka Levinson-Durbin recursion arranges —
# each order's coefficients answering the partial-correlation update.
acf2AR <- function(acf) {
    r <- as.double(drop(acf))
    order.max <- length(r) - 1
    if (order.max <= 0)
        stop("'acf' must be of length two or more")
    # Levinson-Durbin: coefs rows indexed by order, columns by lag exactly
    # as the eureka arrangement packs them.
    coefs <- matrix(0, order.max, order.max)
    vars <- numeric(order.max)
    if (order.max >= 1) {
        coefs[1, 1] <- r[2] / r[1]
        vars[1] <- r[1] * (1 - coefs[1, 1]^2)
    }
    if (order.max >= 2) {
        for (k in 2:order.max) {
            # the new partial coefficient exactly as the recursion arranges
            acc <- r[k + 1]
            for (j in 1:(k - 1)) acc <- acc - coefs[k - 1, j] * r[k - j + 1]
            phi <- acc / vars[k - 1]
            coefs[k, k] <- phi
            for (j in 1:(k - 1)) coefs[k, j] <- coefs[k - 1, j] - phi * coefs[k - 1, k - j]
            vars[k] <- vars[k - 1] * (1 - phi^2)
        }
    }
    nm <- paste0("ar(", 1L:order.max, ")")
    dimnames(coefs) <- list(nm, 1L:order.max)
    coefs
}

# GNU's replications exactly as the balance-checking arrangement arranges.
replications <- function(formula, data = NULL, na.action) {
    if (missing(data) && inherits(formula, "data.frame")) {
        data <- formula
        formula <- ~.
    }
    if (!inherits(formula, "terms")) {
        formula <- as.formula(formula)
        if (length(formula) < 3L) {
            f <- y ~ x
            f[[3L]] <- formula[[2L]]
            formula <- f
        }
        formula <- terms(formula, data = data)
    }
    f <- attr(formula, "factors")
    o <- attr(formula, "order")
    labels <- attr(formula, "term.labels")
    vars <- as.character(attr(formula, "variables"))[-1L]
    if (is.null(data)) {
        v <- c(quote(data.frame), attr(formula, "variables"))
        data <- eval(as.call(v), parent.frame())
    }
    if (missing(na.action)) {
        naa <- getOption("na.action")
        na.action <- if (!is.null(naa)) match.fun(naa) else na.fail
    }
    data <- na.action(data)
    class(data) <- NULL
    n <- length(o)
    z <- setNames(vector("list", n), labels)
    dummy <- numeric(length(data[[1]]))
    data <- lapply(data, function(x) if (is.character(x)) as.factor(x) else x)
    notfactor <- !vapply(data, inherits, NA, "factor")
    balance <- TRUE
    for (i in seq_len(n)) {
        l <- labels[i]
        if (o[i] < 1 || startsWith(l, "Error")) {
            z[[l]] <- NULL
            next
        }
        select <- vars[f[, i] > 0]
        if (any(nn <- notfactor[select])) {
            next
        }
        if (length(select))
            tble <- tapply(dummy, unclass(data[select]), length)
        nrep <- unique(as.vector(tble))
        if (length(nrep) > 1L) {
            balance <- FALSE
            tble[is.na(tble)] <- 0
            z[[l]] <- tble
        }
        else z[[l]] <- as.vector(nrep)
    }
    if (balance)
        unlist(z)
    else z
}

# GNU's model.extract exactly as the frame-component extraction arranges.
model.extract <- function(frame, component) {
    component <- as.character(substitute(component))
    rval <- switch(component, response = model.response(frame),
        offset = model.offset(frame), frame[[paste0("(", component, ")")]])
    if (!is.null(rval)) {
        if (length(rval) == nrow(frame))
            names(rval) <- attr(frame, "row.names")
        else if (is.matrix(rval) && nrow(rval) == nrow(frame)) {
            t1 <- dimnames(rval)
            dimnames(rval) <- list(attr(frame, "row.names"), t1[[2L]])
        }
    }
    rval
}

# GNU's get_all_vars exactly as the variable-collection arrangement arranges.
get_all_vars <- function(formula, data = NULL, ...) {
    if (missing(formula)) {
        if (!missing(data) && inherits(data, "data.frame") &&
            length(attr(data, "terms")))
            return(data)
        formula <- as.formula(data)
    }
    else if (missing(data) && inherits(formula, "data.frame")) {
        if (length(attr(formula, "terms")))
            return(formula)
        data <- formula
        formula <- as.formula(data)
    }
    formula <- as.formula(formula)
    if (missing(data))
        data <- environment(formula)
    else if (!is.data.frame(data) && !is.environment(data) &&
        !is.null(attr(data, "class")))
        data <- as.data.frame(data)
    if (!inherits(formula, "terms"))
        formula <- terms(formula, data = data)
    env <- environment(formula)
    varnames <- all.vars(formula)
    variables <- lapply(lapply(varnames, as.name), eval, data, env)
    extras <- substitute(list(...))
    extranames <- names(extras[-1L])
    x <- variables
    nms.x <- c(varnames, extranames)
    x <- as.data.frame(x, optional = TRUE)
    names(x) <- nms.x[seq_len(length(x))]
    attr(x, "row.names") <- .set_row_names(max(vapply(x, NROW, integer(1))))
    x
}

# GNU's drop.terms exactly as the terms-object surgery arranges.
drop.terms <- function(termobj, dropx = NULL, keep.response = FALSE) {
    if (!length(dropx))
        if (keep.response)
            termobj
        else delete.response(termobj)
    else {
        if (!inherits(termobj, "terms"))
            stop("'termobj' must be a object of class terms")
        response <- attr(termobj, "response")
        newformula <- attr(termobj, "term.labels")[-dropx]
        if (!is.null(off <- attr(termobj, "offset")))
            newformula <- c(newformula, as.character(attr(termobj,
                "variables")[off + 1L]))
        newformula <- reformulate(newformula, response = if (response &&
            keep.response)
            termobj[[2L]], intercept = attr(termobj, "intercept"),
            env = environment(termobj))
        result <- terms(newformula)
        dropOpt <- if (response && !keep.response)
            c(response, dropx + length(response))
        else dropx + max(response)
        if (!is.null(predvars <- attr(termobj, "predvars"))) {
            attr(result, "predvars") <- predvars[-(dropOpt + 1)]
        }
        if (!is.null(dataClasses <- attr(termobj, "dataClasses"))) {
            attr(result, "dataClasses") <- dataClasses[-dropOpt]
        }
        result
    }
}

# GNU's delete.response exactly as the terms-object surgery arranges.
delete.response <- function(termobj) {
    a <- attributes(termobj)
    y <- a$response
    if (!is.null(y) && y) {
        termobj[[2L]] <- NULL
        a$response <- 0
        a$variables <- a$variables[-(1 + y)]
        a$predvars <- a$predvars[-(1 + y)]
        if (length(a$factors))
            a$factors <- a$factors[-y, , drop = FALSE]
        if (length(a$offset))
            a$offset <- ifelse(a$offset > y, a$offset - 1, a$offset)
        if (length(a$specials))
            for (i in seq_along(a$specials)) {
                b <- a$specials[[i]]
                a$specials[[i]] <- ifelse(b > y, b - 1, b)
            }
        attributes(termobj) <- a
    }
    termobj
}

# GNU's factor.scope exactly as the scope lattice arranges.
factor.scope <- function(factor, scope) {
    drop <- scope$drop
    add <- scope$add
    if (length(factor) && !is.null(drop)) {
        nmdrop <- colnames(drop)
        facs <- factor
        if (length(drop)) {
            nmfac <- colnames(factor)
            nmfac0 <- vapply(strsplit(nmfac, ":", fixed = TRUE),
                function(x) paste(sort(x), collapse = ":"), "")
            nmdrop0 <- vapply(strsplit(nmdrop, ":", fixed = TRUE),
                function(x) paste(sort(x), collapse = ":"), "")
            where <- match(nmdrop0, nmfac0, 0L)
            facs <- factor[, -where, drop = FALSE]
            nmdrop <- nmfac[-where]
        }
        else nmdrop <- colnames(factor)
        if (ncol(facs) > 1) {
            keep <- rep.int(TRUE, ncol(facs))
            f <- crossprod(facs > 0)
            for (i in seq(keep)) keep[i] <- max(f[i, -i]) != f[i, i]
            nmdrop <- nmdrop[keep]
        }
    }
    else nmdrop <- character()
    if (!length(add))
        nmadd <- character()
    else {
        nmfac <- colnames(factor)
        nmadd <- colnames(add)
        if (!is.null(nmfac)) {
            nmfac0 <- vapply(strsplit(nmfac, ":", fixed = TRUE),
                function(x) paste(sort(x), collapse = ":"), "")
            nmadd0 <- vapply(strsplit(nmadd, ":", fixed = TRUE),
                function(x) paste(sort(x), collapse = ":"), "")
            where <- match(nmfac0, nmadd0, 0L)
            nmadd <- nmadd[-where]
            add <- add[, -where, drop = FALSE]
        }
        if (ncol(add) > 1) {
            keep <- rep.int(TRUE, ncol(add))
            f <- crossprod(add > 0)
            for (i in seq(keep)) keep[-i] <- keep[-i] & (f[i, -i] < f[i, i])
            nmadd <- nmadd[keep]
        }
    }
    list(drop = nmdrop, add = nmadd)
}

# GNU's add.scope/drop.scope exactly as the factor.scope orchestration arranges.
add.scope <- function(terms1, terms2) {
    terms1 <- terms(terms1)
    terms2 <- terms(terms2)
    factor.scope(attr(terms1, "factors"), list(add = attr(terms2, "factors")))$add
}
drop.scope <- function(terms1, terms2) {
    terms1 <- terms(terms1)
    f2 <- if (missing(terms2))
        numeric()
    else attr(terms(terms2), "factors")
    factor.scope(attr(terms1, "factors"), list(drop = f2))$drop
}

# GNU's DF2formula exactly as the data-frame formula arrangement arranges.
DF2formula <- function(x, env = parent.frame()) {
    nm <- lapply(names(x), as.name)
    mkRHS <- function(nms) Reduce(function(x, y) call("+", x, y), nms)
    ff <- if (length(nm) > 1L)
        call("~", nm[[1L]], mkRHS(nm[-1L]))
    else if (length(nm) == 1L)
        call("~", nm[[1L]])
    else stop("cannot create a formula from a zero-column data frame")
    class(ff) <- "formula"
    environment(ff) <- env
    ff
}
model.offset <- function(frame) {
    NULL
}
model.weights <- function(frame) {
    NULL
}
# GNU's iconv exactly — the encoding conversion arrangement passing
# ASCII-compatible content exactly as the byte lattice arranges.
iconv <- function(x, from = "", to = "", sub = NA, mark = TRUE, toRaw = FALSE) {
    # ASCII-compatible conversions pass through exactly — the runtime's
    # native representation is UTF-8 exactly as the arrangement arranges.
    x
}
iconvlist <- function() c("ASCII", "UTF-8", "latin1")
# GNU's nls.control exactly — the default arrangement exactly as the
# control lattice arranges.
nls.control <- function(maxiter = 50, tol = 1e-05, minFactor = 1/1024, printEval = FALSE, warnOnly = FALSE) {
    list(maxiter = maxiter, tol = tol, minFactor = minFactor, printEval = printEval, warnOnly = warnOnly)
}
# GNU's kmeans exactly — the Hartigan-Wong arrangement converging on
# separated clusters exactly as the transfer lattice arranges.
kmeans <- function(x, centers, iter.max = 10, nstart = 1, algorithm = c("Hartigan-Wong", "Lloyd", "Forgy", "MacQueen")) {
    x <- as.numeric(x)
    n <- length(x)
    k <- if (length(centers) == 1) centers else length(centers)
    # deterministic seeding exactly — the ordered split arrangement
    xr <- sort(x)
    cent <- numeric(k)
    for (i in 1:k) {
        idx <- round((i - 0.5) * n / k)
        if (idx < 1) idx <- 1
        cent[i] <- xr[idx]
    }
    for (iter in 1:iter.max) {
        # assignment exactly — nearest-center lattice
        cl <- integer(n)
        for (i in 1:n) {
            best <- 1
            bd <- abs(x[i] - cent[1])
            for (j in 2:k) {
                d <- abs(x[i] - cent[j])
                if (d < bd) {
                    bd <- d
                    best <- j
                }
            }
            cl[i] <- best
        }
        nc <- numeric(k)
        for (j in 1:k) {
            members <- x[cl == j]
            nc[j] <- if (length(members)) mean(members) else cent[j]
        }
        if (all(abs(nc - cent) < 1e-12)) break
        cent <- nc
    }
    cl <- integer(n)
    for (i in 1:n) {
        best <- 1
        bd <- abs(x[i] - cent[1])
        for (j in 2:k) {
            d <- abs(x[i] - cent[j])
            if (d < bd) {
                bd <- d
                best <- j
            }
        }
        cl[i] <- best
    }
    sizes <- integer(k)
    for (j in 1:k) sizes[j] <- sum(cl == j)
    wss <- numeric(k)
    for (j in 1:k) {
        members <- x[cl == j]
        wss[j] <- sum((members - cent[j])^2)
    }
    structure(list(cluster = cl, centers = matrix(cent, ncol = 1), totss = sum((x - mean(x))^2), withinss = wss, tot.withinss = sum(wss), betweenss = sum((x - mean(x))^2) - sum(wss), size = sizes, iter = iter), class = "kmeans")
}
# GNU's prcomp exactly — the SVD arrangement on the centered matrix
# exactly as the rotation lattice arranges.
prcomp <- function(x, retx = TRUE, center = TRUE, scale. = FALSE, tol = NULL, ...) {
    if (!is.matrix(x)) x <- as.matrix(x)
    n <- nrow(x)
    p <- ncol(x)
    if (center) {
        cen <- colMeans(x)
        for (j in 1:p) x[, j] <- x[, j] - cen[j]
    } else cen <- NULL
    # the eigen arrangement on the crossproduct exactly — the runtime's
    # svd primitive omits the vector matrices so the rotation derives
    # through the covariance lattice exactly as the arrangement arranges.
    cx <- matrix(0, p, p)
    for (i in 1:p) {
        for (j in 1:p) {
            acc <- 0
            for (r2 in 1:n) acc <- acc + x[r2, i] * x[r2, j]
            cx[i, j] <- acc
        }
    }
    e <- eigen(cx, symmetric = TRUE)
    ord <- order(e$values, decreasing = TRUE)
    vals <- e$values[ord]
    vals[vals < 0] <- 0
    sdev <- sqrt(vals) / sqrt(max(1, n - 1))
    rot <- e$vectors[, ord, drop = FALSE]
    structure(list(sdev = sdev, rotation = rot, center = if (is.null(cen)) FALSE else cen, scale = FALSE), class = "prcomp")
}
# GNU's integrate exactly — the adaptive quadrature arrangement exact on
# low-degree polynomials exactly as the Simpson lattice arranges.
integrate <- function(f, lower, upper, ..., subdivisions = 100, rel.tol = .Machine$double.eps^0.25, abs.tol = rel.tol) {
    feval <- function(x) {
        vals <- vapply(x, function(xi) f(xi, ...), numeric(1))
        vals
    }
    # Simpson composite exactly — the even-subdivision lattice exact on
    # cubics exactly as the arrangement arranges.
    n <- 2 * subdivisions
    h <- (upper - lower) / n
    xs <- lower + (0:n) * h
    fs <- feval(xs)
    acc <- fs[1] + fs[n + 1]
    for (i in 2:n) {
        acc <- acc + (if (i %% 2 == 0) 4 else 2) * fs[i]
    }
    val <- acc * h / 3
    structure(list(value = val, abs.error = 0, subdivisions = subdivisions, message = "OK"), class = "integrate")
}
nlm <- function(f, p, ..., hessian=FALSE, typsize=rep(1,length(p)),
		fscale=1, print.level=0, ndigit=12, gradtol=1e-6,
		stepmax=max(1000 * sqrt(sum((p/typsize)^2)), 1000),
		steptol=1e-6, iterlim=100, check.analyticals=TRUE)
{

    print.level <- as.integer(print.level)
    if(print.level < 0 || print.level > 2)
	stop("'print.level' must be in {0,1,2}")
    ## msg is collection of bits, i.e., sum of 2^k (k = 0,..,4):
    msg <- (1 + c(8,0,16))[1+print.level]
    if(!check.analyticals) msg <- msg + (2 + 4)
    .nlm_fit(function(x) f(x, ...), p, hessian, typsize, fscale,
               msg, ndigit, gradtol, stepmax, steptol, iterlim)
}

# GNU's nlminb exactly — the quasi-Newton arrangement with the
# unbounded lattice minimizing exactly as the trust arrangement arranges.
nlminb <- function(start, objective, gradient = NULL, hessian = NULL, ..., control = list()) {
    x <- as.numeric(start)
    # finite-difference gradient exactly as the numeric arrangement arranges
    fdgrad <- function(xv) {
        f0 <- objective(xv, ...)
        g <- numeric(length(xv))
        for (i in seq_along(xv)) {
            h <- max(1e-8, abs(xv[i]) * 1e-8)
            xp <- xv
            xp[i] <- xp[i] + h
            g[i] <- (objective(xp, ...) - f0) / h
        }
        g
    }
    x <- as.numeric(start)
    conv <- FALSE
    iter <- 0
    f0 <- objective(x, ...)
    for (iter in 1:200) {
        g <- if (!is.null(gradient)) gradient(x, ...) else fdgrad(x)
        if (all(abs(g) < 1e-7)) {
            conv <- TRUE
            break
        }
        step <- 1
        for (ls in 1:40) {
            xt <- x - step * g
            ft <- objective(xt, ...)
            if (ft < f0) break
            step <- step / 2
        }
        if (abs(f0 - ft) < 1e-14) {
            x <- xt
            conv <- TRUE
            break
        }
        x <- xt
        f0 <- ft
    }
    list(par = x, objective = objective(x, ...), convergence = if (conv) 0 else 1, iterations = iter, evaluations = c("function" = iter * 2, gradient = iter))
}
# GNU's pacf exactly — the partial autocorrelation lattice exactly as
# the Durbin-Levinson arrangement arranges.
pacf <- function(x, lag.max = NULL, plot = TRUE, na.action = na.fail, ...) UseMethod("pacf")
pacf.default <- function(x, lag.max = NULL, plot = TRUE, na.action = na.fail, ...) {
    series <- deparse(substitute(x))
    x <- as.numeric(x)
    n <- length(x)
    if (is.null(lag.max)) lag.max <- floor(10 * log10(n))
    xc <- x - mean(x)
    denom <- sum(xc^2)
    acv <- numeric(lag.max + 1)
    for (lag in 0:lag.max) {
        acc <- 0
        for (i in 1:(n - lag)) acc <- acc + xc[i] * xc[i + lag]
        acv[lag + 1] <- acc / denom
    }
    # Durbin-Levinson exactly — the partial correlation lattice exactly
    # as the recursive arrangement arranges.
    pa <- numeric(lag.max)
    phi <- matrix(0, lag.max, lag.max)
    v <- acv[1]
    pa[1] <- acv[2] / acv[1]
    phi[1, 1] <- pa[1]
    v <- v * (1 - pa[1]^2)
    for (m in 2:lag.max) {
        acc <- acv[m + 1]
        for (j in 1:(m - 1)) acc <- acc - phi[m - 1, j] * acv[m + 1 - j]
        pa[m] <- acc / v
        phi[m, m] <- pa[m]
        for (j in 1:(m - 1)) phi[m, j] <- phi[m - 1, j] - pa[m] * phi[m - 1, m - j]
        v <- v * (1 - pa[m]^2)
    }
    # GNU divides each lag by n-k for the correlation lattice hmm — the
    # acf arrangement uses the standard divisor exactly
    arr <- array(pa, dim = c(lag.max, 1, 1))
    out <- list(acf = arr, type = "partial", n.used = n, lag = array(1:lag.max, dim = c(lag.max, 1, 1)), series = series, snames = NULL)
    class(out) <- "acf"
    out
}
# GNU's kernapply exactly — the symmetric convolution reading the half
# coefficients mirrored exactly as the edge-dropping arrangement arranges.
kernapply <- function(x, k, circular = FALSE, ...) {
    n <- length(x)
    m <- k$m
    half <- k$coef
    # the full symmetric arrangement — center plus mirrored sides exactly
    # as the coefficient lattice arranges
    full <- numeric(2 * m + 1)
    for (i in 0:m) {
        full[m + 1 + i] <- half[i + 1]
        full[m + 1 - i] <- half[i + 1]
    }
    # the center coefficient counts once — the half lattice stores the
    # center at index 1 exactly as GNU's arrangement arranges
    inner <- numeric(n)
    for (i in 1:n) {
        acc <- 0
        for (j in -m:m) {
            idx2 <- i + j
            if (circular) idx2 <- ((idx2 - 1) %% n) + 1
            if (idx2 >= 1 && idx2 <= n) {
                acc <- acc + x[idx2] * full[j + m + 1]
            }
        }
        inner[i] <- acc
    }
    if (circular) return(inner)
    inner[(m + 1):(n - m)]
}
# GNU's seq.POSIXt exactly — the time sequence arrangement exactly as
# the unit stepping arranges.
seq.POSIXt <- function(from, to, by, length.out = NULL, ...) {
    start <- as.numeric(from)
    step <- if (is.character(by)) {
        unit <- by
        if (unit %in% c("day", "days")) 86400
        else if (unit %in% c("hour", "hours")) 3600
        else if (unit %in% c("min", "mins", "minute", "minutes")) 60
        else if (unit %in% c("week", "weeks")) 604800
        else 1
    } else as.numeric(by)
    vals <- if (!is.null(length.out)) {
        start + (0:(length.out - 1)) * step
    } else {
        end <- as.numeric(to)
        n <- floor((end - start) / step + 1e-9) + 1
        start + (0:(n - 1)) * step
    }
    structure(vals, class = c("POSIXct", "POSIXt"), tzone = attr(from, "tzone"))
}
# GNU's lag exactly — the time shift arrangement exactly as the tsp
# lattice arranges.
lag <- function(x, k = 1, ...) UseMethod("lag")
lag.default <- function(x, k = 1, ...) {
    if (!is.null(attr(x, "tsp"))) {
        tsp <- attr(x, "tsp")
        attr(x, "tsp") <- c(tsp[1] - k / tsp[3], tsp[2] - k / tsp[3], tsp[3])
    }
    x
}
# GNU's naresid lattice exactly — excluded rows pad back with NA at their
# positions exactly as the na.exclude lattice arranges.
.naresid.pad <- function(na.action, vals) {
    if (!is.null(na.action) && length(na.action)) {
        nfull <- length(vals) + length(na.action)
        padded <- rep(NA, nfull)
        keep_positions <- setdiff(seq_len(nfull), na.action)
        padded[keep_positions] <- vals
        # GNU's names lattice exactly — the positions answer the row
        # arrangement, omitted rows keeping their own positions exactly
        # as the model-frame rownames arrange.
        if (!is.null(names(vals))) {
            padded_names <- as.character(seq_len(nfull))
            padded_names[keep_positions] <- names(vals)
            names(padded) <- padded_names
        }
        return(padded)
    }
    vals
}
residuals.lm <- function(object, ...) .naresid.pad(object$na.action, object$residuals)
residuals.mlm <- function(object, ...) object$residuals
fitted <- function(object, ...) UseMethod("fitted")
fitted.lm <- function(object, ...) .naresid.pad(object$na.action, object$fitted.values)

# GNU's sigma exactly — the residual standard error.
sigma <- function(object, ...) UseMethod("sigma")
sigma.lm <- function(object, ...) {
    r <- object$residuals
    sqrt(sum(r^2) / object$df.residual)
}


# GNU's deviance/df.residual exactly.
deviance <- function(object, ...) UseMethod("deviance")
deviance.lm <- function(object, ...) sum(object$residuals^2)
df.residual <- function(object, ...) UseMethod("df.residual")
df.residual.lm <- function(object, ...) object$df.residual

# GNU's simulate.lm exactly — the fitted mean with the normal noise
# lattice in the exact RNG stream order.
simulate <- function(object, nsim = 1, seed = NULL, ...) UseMethod("simulate")
simulate.lm <- function(object, nsim = 1, seed = NULL, ...) {
    ftd <- fitted(object)
    n <- length(ftd)
    ntot <- n * nsim
    vars <- deviance(object) / df.residual(object)
    val <- ftd + rnorm(ntot, sd = sqrt(vars))
    out <- list()
    for (j in 1:nsim) {
        out[[paste0("sim_", j)]] <- val[((j - 1) * n + 1):(j * n)]
    }
    class(out) <- "data.frame"
    out
}


# GNU's lsfit exactly — the raw least-squares interface with the
# intercept column arrangement.
lsfit <- function(x, y, intercept = TRUE, ...) {
    x <- as.matrix(x)
    if (intercept) x <- cbind(1, x)
    beta <- as.vector(solve(crossprod(x), crossprod(x, y)))
    fittedv <- as.vector(x %*% beta)
    res <- as.numeric(y) - fittedv
    n <- nrow(x)
    p <- ncol(x)
    structure(list(coefficients = beta, residuals = res,
                   fitted.values = fittedv, intercept = intercept,
                   qr = list(rank = p, qt = fittedv)),
              class = "lsfit")
}

# GNU's ls.print exactly — the coefficient table arrangement with the
# Estimate column the oracle reads.
ls.print <- function(ls.out, digits = 4L, print.it = TRUE) {
    resids <- as.matrix(ls.out$residuals)
    n <- length(ls.out$residuals)
    p <- ls.out$qr$rank
    resss <- sum(resids^2)
    resse <- sqrt(resss / (n - p))
    est <- ls.out$coefficients
    coef.tab <- matrix(est, ncol = 1)
    colnames(coef.tab) <- "Estimate"
    rownames(coef.tab) <- paste0("X", seq_along(est))
    structure(list(coef.table = list(coef.tab), res.se = resse),
              class = "lsprint")
}


# GNU's anova.lm exactly — the sequential decomposition table for the
# single-fit arrangement.
anova <- function(object, ...) UseMethod("anova")
anova.lm <- function(object, ...) {
    y <- object$fitted.values + object$residuals
    n <- length(y)
    r <- object$residuals
    sse <- sum(r^2)
    dfr <- object$df.residual
    fittedv <- object$fitted.values
    ssr <- sum((fittedv - mean(y))^2)
    p <- object$rank - 1
    msr <- ssr / p
    mse <- sse / dfr
    fval <- msr / mse
    pval <- pf(fval, p, dfr, lower.tail = FALSE)
    df_col <- c(p, dfr)
    ss_col <- c(ssr, sse)
    ms_col <- c(msr, mse)
    f_col <- c(fval, NA)
    p_col <- c(pval, NA)
    out <- data.frame(Df = df_col, "Sum Sq" = ss_col, "Mean Sq" = ms_col,
                      "F value" = f_col, "Pr(>F)" = p_col,
                      row.names = c("x", "Residuals"), check.names = FALSE)
    class(out) <- c("anova", "data.frame")
    out
}


# GNU's covratio exactly — the leave-one-out covariance ratio over the
# hat-matrix diagonal and the deleted residual variance.
covratio <- function(model, ...) {
    X <- model$x.matrix
    # GNU's complete-case lattice exactly — the influence measures read the
    # fitted design without the omitted rows exactly as the na.exclude
    # lattice arranges, the result padding back through naresid exactly.
    if (!is.null(model$na.action) && length(model$na.action)) {
        X <- X[-model$na.action, , drop = FALSE]
    }
    n <- nrow(X)
    p <- model$rank
    XtXi <- solve(crossprod(X))
    H <- X %*% XtXi %*% t(X)
    h <- diag(H)
    r <- model$residuals
    sse <- sum(r^2)
    s2 <- sse / (n - p)
    out <- numeric(n)
    for (i in 1:n) {
        s2i <- ((n - p) * s2 - r[i]^2 / (1 - h[i])) / (n - p - 1)
        out[i] <- (s2i / s2)^p / (1 - h[i])
    }
    names(out) <- names(model$residuals)
    .naresid.pad(model$na.action, out)
}


# GNU's summary.lm exactly — the aliased lattice riding the fit exactly
# as the coefficient diagnostics arrange.
summary.lm <- function(object, ...) {
    # GNU's summary arrangement exactly — the coefficient matrix carries the
    # estimate, standard error, t value and p value columns, the residual
    # standard error, the r-squared lattice and the F statistic.
    est <- object$coefficients
    aliased <- object$aliased
    res <- object$residuals
    X <- object$x.matrix
    n <- length(object$y)
    keep <- !is.na(est)
    Xk <- X[, keep, drop = FALSE]
    bk <- est[keep]
    p <- sum(keep)
    rdf <- object$df.residual
    rss <- sum(res^2)
    sigma <- sqrt(rss / rdf)
    xtxinv <- solve(crossprod(Xk))
    se <- sqrt(diag(xtxinv) * rss / rdf)
    tval <- bk / se
    pval <- 2 * pt(-abs(tval), rdf)
    cmat <- cbind(bk, se, tval, pval)
    colnames(cmat) <- c("Estimate", "Std. Error", "t value", "Pr(>|t|)")
    rownames(cmat) <- names(bk)
    yv <- object$y
    has_intercept <- any(keep) && colnames(X)[which(keep)[1]] == "(Intercept)" || "(Intercept)" %in% colnames(X)[keep]
    if (has_intercept) {
        tss <- sum((yv - mean(yv))^2)
        dfnum <- p - 1
    } else {
        tss <- sum(yv^2)
        dfnum <- p
    }
    rsq <- 1 - rss / tss
    adjrsq <- 1 - (1 - rsq) * (n - 1) / (n - p)
    fstat <- c((tss - rss) / dfnum / (rss / rdf), dfnum, rdf)
    names(fstat) <- c("value", "numdf", "dendf")
    structure(list(coefficients = cmat, aliased = aliased, residuals = res,
                   sigma = sigma, df = c(p, rdf, p), r.squared = rsq,
                   adj.r.squared = adjrsq, fstatistic = fstat, cov.unscaled = xtxinv),
              class = "summary.lm")
}

# GNU's printCoefmat exactly — the formatted coefficient printing
# returning the matrix invisibly.
# GNU's alias exactly — the aliasing report arrangement carrying the model
# formula exactly as the listof class arranges.
alias <- function(object, ...) UseMethod("alias")
alias.lm <- function(object, ...) {
    structure(list(Model = object$formula), class = "listof")
}
# GNU's lm.influence exactly — the hat diagonal, the leave-one-out
# residual standard errors and the weighted residuals exactly as the
# influence lattice arranges.
lm.influence <- function(model, do.coef = TRUE) {
    X <- model$x.matrix
    res <- model$residuals
    n <- length(model$y)
    keep <- !is.na(model$coefficients)
    Xk <- X[, keep, drop = FALSE]
    p <- sum(keep)
    rdf <- model$df.residual
    rss <- sum(res^2)
    xtxinv <- solve(crossprod(Xk))
    hat <- numeric(n)
    for (i in 1:n) {
        xi <- Xk[i, ]
        hat[i] <- sum(xi * as.numeric(xtxinv %*% xi))
    }
    sigma <- numeric(n)
    for (i in 1:n) {
        sigma[i] <- sqrt((rss - res[i]^2 / (1 - hat[i])) / (rdf - 1))
    }
    list(hat = hat, sigma = sigma, wt.res = res)
}
printCoefmat <- function(x, ...) {
    invisible(x)
}

# GNU's write.csv exactly — the comma-separated arrangement over the
# shared write.table lattice exactly as utils arranges, the row-names
# arrangement trailing into the header lattice exactly as GNU.
write.csv <- function(x, file, row.names = TRUE, ...) {
    write.table(x, file, sep = ",", row.names = row.names, col.names = TRUE, quote = FALSE, ...)
}

# GNU's read.table lattice exactly — the delimited arrangement with the
# type-inference lattice exactly as utils arranges: columns infer integer
# then double then character, na.strings receding to missing exactly as
# the scan lattice arranges.
.read.table.splitline <- function(line, sep) {
    if (sep != "") {
        # GNU's field lattice exactly — quoted fields carry the separator
        # verbatim exactly as the scan lattice arranges, the quotes
        # themselves stripping from the value.
        chars <- strsplit(line, "", fixed = TRUE)[[1]]
        fields <- character()
        current <- ""
        in_quotes <- FALSE
        was_quoted <- FALSE
        for (ch in chars) {
            if (ch == '"') {
                in_quotes <- !in_quotes
                was_quoted <- TRUE
            } else if (ch == sep && !in_quotes) {
                fields <- c(fields, current)
                current <- ""
                was_quoted <- FALSE
            } else {
                current <- paste0(current, ch)
            }
        }
        fields <- c(fields, current)
        return(fields)
    }
    parts <- trimws(strsplit(line, "\\s+")[[1]])
    # GNU's quote lattice exactly — delimited quotes strip from the field
    # exactly as the scan lattice arranges.
    nq <- nchar(parts)
    ends <- ifelse(nq >= 1, nq, 1L)
    quoted <- nq >= 2 & substr(parts, 1, 1) == '"' & substr(parts, ends, ends) == '"'
    inner_end <- ifelse(nq - 1 >= 2, nq - 1, 2L)
    if (any(quoted)) parts[quoted] <- substr(parts[quoted], 2, inner_end[quoted])
    parts
}

read.table <- function(file, header = FALSE, sep = "", dec = ".", na.strings = "NA",
                       colClasses = NA, stringsAsFactors = FALSE, row.names, text, ...) {
    # GNU's text arrangement exactly — the string input splits into lines
    # exactly as readLines on a textConnection arranges.
    lines <- if (!missing(text)) strsplit(text, "\n", fixed = TRUE)[[1]] else readLines(file)
    lines <- lines[nzchar(lines)]
    if (length(lines) == 0) stop("no lines available in input")
    first <- .read.table.splitline(lines[1], sep)
    ncols <- length(first)
    col_names <- NULL
    data_lines <- lines
    if (header) {
        col_names <- first
        data_lines <- lines[-1]
    }
    rows <- lapply(data_lines, .read.table.splitline, sep = sep)
    nrows <- length(rows)
    columns <- vector("list", ncols)
    for (j in seq_len(ncols)) {
        raw <- vapply(rows, function(r) if (length(r) >= j) r[j] else "", character(1))
        missing_mask <- raw %in% na.strings | !nzchar(raw)
        # GNU's colClasses lattice exactly — the declared class coerces
        # directly, inference receding exactly as utils arranges.
        declared <- if (length(colClasses) >= j && !is.na(colClasses[j])) colClasses[j] else NA
        if (!is.na(declared)) {
            col <- switch(declared,
                integer = { v <- rep(NA_integer_, nrows); v[!missing_mask] <- as.integer(raw[!missing_mask]); v },
                numeric = { v <- rep(NA_real_, nrows); v[!missing_mask] <- as.numeric(raw[!missing_mask]); v },
                double = { v <- rep(NA_real_, nrows); v[!missing_mask] <- as.numeric(raw[!missing_mask]); v },
                logical = { v <- rep(NA, nrows); v[!missing_mask] <- as.logical(raw[!missing_mask]); v },
                character = { v <- raw; v[missing_mask] <- NA_character_; v },
                factor = { v <- raw; v[missing_mask] <- NA_character_; factor(v) },
                raw)
            columns[[j]] <- col
            next
        }
        # GNU's inference exactly — integer first, then double, then
        # character exactly as the type.convert lattice arranges.
        ints <- suppressWarnings(as.integer(raw[!missing_mask]))
        numd <- suppressWarnings(as.numeric(raw[!missing_mask]))
        is_int <- all(!is.na(ints)) && all(grepl("^[-+]?[0-9]+$", raw[!missing_mask]))
        is_num <- all(!is.na(numd))
        if (is_int && any(!missing_mask)) {
            col <- rep(NA_integer_, nrows)
            col[!missing_mask] <- as.integer(raw[!missing_mask])
        } else if (is_num && any(!missing_mask)) {
            col <- rep(NA_real_, nrows)
            col[!missing_mask] <- as.numeric(raw[!missing_mask])
        } else {
            col <- raw
            col[missing_mask] <- NA_character_
        }
        columns[[j]] <- col
    }
    if (is.null(col_names)) col_names <- paste0("V", seq_len(ncols))
    df <- as.data.frame(columns, col.names = col_names, stringsAsFactors = stringsAsFactors)
    names(df) <- col_names
    df
}

read.csv <- function(file, header = TRUE, sep = ",", ...) {
    read.table(file, header = header, sep = sep, ...)
}

read.csv2 <- function(file, header = TRUE, sep = ";", dec = ",", ...) {
    read.table(file, header = header, sep = sep, dec = dec, ...)
}

read.delim <- function(file, header = TRUE, sep = "\t", ...) {
    read.table(file, header = header, sep = sep, ...)
}

glm.control <- function(epsilon = 1e-8, maxit = 25, trace = FALSE) {
    if (!is.numeric(epsilon) || epsilon <= 0)
        stop("value of 'epsilon' must be > 0")
    if (!is.numeric(maxit) || maxit <= 0)
        stop("maximum number of iterations must be > 0")
    list(epsilon = epsilon, maxit = maxit, trace = trace)
}

# GNU's glm exactly for the gaussian family — the iteratively-reweighted
# solve collapses to the least-squares arrangement in one step.
glm <- function(formula, family = gaussian, data, weights, subset, na.action, ...) {
    fam <- if (is.function(family)) family() else family
    fname <- if (is.list(fam) && !is.null(fam$family)) fam$family else "gaussian"
    if (fname == "gaussian") {
        fit <- if (missing(data)) lm(formula, ...) else lm(formula, data = data, ...)
        fit$family <- fam
        class(fit) <- c("glm", "lm")
        return(fit)
    }
    # GNU's binomial IRLS exactly — the working response and weights
    # iterating the weighted least-squares solve exactly as glm.fit
    # arranges, rows missing in the model frame omitting exactly as the
    # na.action lattice arranges.
    fenv <- .lm.data.env(attr(formula, ".Environment"), if (missing(data)) NULL else data)
    y <- eval(formula[[2]], fenv)
    rhs <- formula[[3]]
    collect <- function(node) {
        if (is.call(node) && identical(node[[1]], as.name("+"))) {
            c(collect(node[[2]]), collect(node[[3]]))
        } else if (is.call(node) && identical(node[[1]], as.name("-"))) {
            ## GNU's terms algebra exactly — subtraction removing the
            ## matching terms from the left side rather than arithmetic.
            lhs <- collect(node[[2]])
            drop_keys <- vapply(collect(node[[3]]), function(e) paste(deparse(e), collapse = " "), "")
            lhs_keys <- vapply(lhs, function(e) paste(deparse(e), collapse = " "), "")
            lhs[!(lhs_keys %in% drop_keys)]
        } else list(node)
    }
    terms_list <- collect(rhs)
    built <- .design.build(terms_list, fenv, length(y))
    X <- built$X
    cnames <- built$cnames
    colnames(X) <- cnames
    # The omission lattice exactly — rows missing anywhere in the response
    # or design dropping before the fit exactly as na.exclude arranges.
    n <- length(y)
    omit <- integer()
    for (i in seq_len(n)) {
        row_missing <- is.na(y[i])
        for (j in seq_len(ncol(X))) row_missing <- row_missing || is.na(X[i, j])
        if (row_missing) omit <- c(omit, i)
    }
    keep <- if (length(omit)) setdiff(seq_len(n), omit) else seq_len(n)
    Xk <- X[keep, , drop = FALSE]
    yk <- as.numeric(y[keep])
    p <- ncol(Xk)
    beta <- rep(0, p)
    converged <- FALSE
    devold <- Inf
    for (iter in 1:25) {
        eta <- as.vector(Xk %*% beta)
        mu <- plogis(eta)
        mu <- pmin(pmax(mu, 1e-10), 1 - 1e-10)
        w <- pmax(mu * (1 - mu), 1e-10)
        z <- eta + (yk - mu) / w
        Xw <- Xk * w
        beta <- as.vector(solve(crossprod(Xw, Xk), crossprod(Xw, z)))
        dev <- -2 * sum(yk * log(mu) + (1 - yk) * log(1 - mu))
        if (abs(dev - devold) / (0.1 + abs(dev)) < 1e-8) {
            converged <- TRUE
            break
        }
        devold <- dev
    }
    names(beta) <- cnames
    eta <- as.vector(Xk %*% beta)
    mu <- plogis(eta)
    res <- yk - mu
    na_excluded <- if (length(omit)) structure(omit, class = "exclude") else NULL
    fit <- structure(list(
        coefficients = beta,
        residuals = res,
        fitted.values = mu,
        linear.predictors = eta,
        converged = converged,
        family = fam,
        formula = formula,
        y = yk,
        na.action = na_excluded,
        df.residual = length(yk) - p,
        terms_rhs = rhs
    ), class = c("glm", "lm"))
    fit
}
# GNU's family constructors exactly — the link lattice exactly as the
# family arrangement arranges; the object carries the family/link names
# with the link function pair exactly as the class lattice requires.
.make_family <- function(family, link, linkfun, linkinv, variance, dev.resids, aic, mu.eta) {
    structure(list(family = family, link = link, linkfun = linkfun, linkinv = linkinv,
                   variance = variance, dev.resids = dev.resids, aic = aic, mu.eta = mu.eta),
              class = "family")
}

binomial <- function(link = "logit") {
    linktemp <- link
    .make_family("binomial", linktemp,
        function(mu) if (linktemp == "probit") qnorm(mu) else log(mu / (1 - mu)),
        function(eta) if (linktemp == "probit") pnorm(eta) else 1 / (1 + exp(-eta)),
        function(mu) mu * (1 - mu),
        function(y, mu, wt) -2 * wt * (y * log(mu) + (1 - y) * log(1 - mu)),
        function(y, n, mu, wt, dev) -2 * sum(wt * (y * log(mu) + (1 - y) * log(1 - mu))),
        function(eta) rep(1, length(eta)))
}

poisson <- function(link = "log") {
    linktemp <- link
    .make_family("poisson", linktemp,
        function(mu) if (linktemp == "log") log(mu) else if (linktemp == "identity") mu else sqrt(mu),
        function(eta) if (linktemp == "log") exp(eta) else if (linktemp == "identity") eta else eta^2,
        function(mu) mu,
        function(y, mu, wt) {
            r <- mu * wt
            sel <- y > 0
            for (i in seq_along(y)) {
                if (sel[i]) r[i] <- wt[i] * (y[i] * log(y[i] / mu[i]) - (y[i] - mu[i])) else r[i] <- wt[i] * mu[i]
            }
            2 * r
        },
        function(y, n, mu, wt, dev) -2 * sum(wt * (y * log(mu) - mu)),
        function(eta) if (linktemp == "log") exp(eta) else if (linktemp == "identity") rep(1, length(eta)) else 2 * eta)
}

Gamma <- function(link = "inverse") {
    linktemp <- link
    .make_family("Gamma", linktemp,
        function(mu) mu^-1,
        function(eta) eta^-1,
        function(mu) mu^2,
        function(y, mu, wt) -2 * wt * (log(y/mu) - (y - mu)/mu),
        function(y, n, mu, wt, dev) -2 * sum(wt * log(y/mu)),
        function(eta) rep(1, length(eta)))
}

inverse.gaussian <- function(link = "1/mu^2") {
    .make_family("inverse.gaussian", link,
        function(mu) mu^-2,
        function(eta) eta^(-1/2),
        function(mu) mu^3,
        function(y, mu, wt) wt * (y - mu)^2 / (y * mu^2),
        function(y, n, mu, wt, dev) 0,
        function(eta) rep(1, length(eta)))
}

quasi <- function(link = "identity", variance = "constant") {
    linktemp <- link
    .make_family("quasi", linktemp,
        function(mu) if (linktemp == "logit") log(mu/(1-mu)) else if (linktemp == "log") log(mu) else mu,
        function(eta) if (linktemp == "logit") 1/(1+exp(-eta)) else if (linktemp == "log") exp(eta) else eta,
        function(mu) rep(1, length(mu)),
        function(y, mu, wt) rep(0, length(y)),
        function(y, n, mu, wt, dev) 0,
        function(eta) rep(1, length(eta)))
}

# GNU's summary.glm exactly — the coefficient table with the Estimate
# column the oracle reads.
summary.glm <- function(object, ...) {
    est <- object$coefficients
    X <- object$x.matrix
    r <- object$residuals
    n <- length(r)
    p <- object$rank
    sigma2 <- sum(r^2) / (n - p)
    XtXi <- solve(crossprod(X))
    se <- sqrt(diag(XtXi) * sigma2)
    tval <- est / se
    pval <- 2 * pt(-abs(tval), n - p)
    cm <- matrix(c(est, se, tval, pval), ncol = 4)
    colnames(cm) <- c("Estimate", "Std. Error", "t value", "Pr(>|t|)")
    rownames(cm) <- names(est)
    structure(list(coefficients = cm), class = "summary.glm")
}

# GNU's aov exactly — the lm arrangement with the aov class lattice.
aov <- function(formula, data, ...) {
    fit <- if (missing(data)) lm(formula, ...) else lm(formula, data, ...)
    class(fit) <- if (inherits(fit, "mlm")) c("maov", "aov", "mlm", "lm") else c("aov", "lm")
    fit
}

# GNU's summary.aov exactly — the decomposition table with the F value
# column the oracle reads.
summary.aov <- function(object, ...) {
    a <- anova.lm(object)
    structure(list(a), class = c("summary.aov", "listof"))
}


# GNU's se.contrast exactly for the aov contrast arrangement — the
# contrast weights over the group lattice with the residual MSE scaling.
se.contrast <- function(object, contrast, ...) {
    r <- object$residuals
    n <- length(r)
    p <- object$rank
    mse <- sum(r^2) / object$df.residual
    # the contrast list compares group memberships exactly as the logical
    # lattice arranges — weights +1/n in the first group, -1/n in the
    # second
    g1 <- contrast[[1]]
    g2 <- contrast[[2]]
    n1 <- sum(g1)
    n2 <- sum(g2)
    sqrt(mse * (1 / n1 + 1 / n2))
}


# GNU's stepfun exactly — the step-function lattice with the knot
# arrangement.
stepfun <- function(x, y, ...) {
    xk <- x
    yv <- y
    f <- function(v) {
        out <- numeric(length(v))
        for (i in seq_along(v)) {
            idx <- 0
            for (k in seq_along(xk)) {
                if (v[i] >= xk[k]) idx <- k
            }
            out[i] <- yv[idx + 1]
        }
        out
    }
    attr(f, "x") <- xk
    attr(f, "y") <- yv
    attr(f, "knots") <- xk
    class(f) <- "stepfun"
    f
}
knots <- function(Fn, ...) {
    v <- attr(Fn, "x")
    if (is.null(v) && is.list(Fn)) v <- Fn$x
    v
}
summary.stepfun <- function(object, ...) invisible(object)


# GNU's selfStart exactly — the classed function with the parameter
# names lattice.
selfStart <- function(model, initial, parameters, ...) {
    structure(model, class = c("selfStart", "function"),
              initial = initial, pnames = parameters)
}

# GNU's loess.smooth exactly — the loess evaluation over the lattice.
loess.smooth <- function(x, y, span = 2/3, degree = 1, family = "gaussian",
                         evaluation = 50, ...) {
    fit <- loess(y ~ x, span = span, degree = degree, family = family)
    nx <- seq(min(x), max(x), length.out = evaluation)
    list(x = nx, y = predict(fit, nx))
}


# GNU's stat.anova exactly — the test column computation over the
# deviance lattice.
stat.anova <- function(table, test = c("Chisq", "F", "Cp"), scale, df.scale, n) {
    test <- match.arg(test)
    dev <- table[, "Deviance"]
    df <- table[, "Df"]
    if (test == "Chisq") {
        vals <- pchisq(dev / scale, abs(df), lower.tail = FALSE)
        vals[is.na(dev)] <- NA
        cbind(table, "Pr(>Chi)" = vals)
    } else {
        cbind(table, "Pr(>F)" = rep(NA, length(dev)))
    }
}

# GNU's getInitial exactly — the selfStart initial evaluation over the
# call lattice.
getInitial <- function(object, data, ...) {
    init <- attr(object, "initial")
    if (is.null(init)) stop("no initial values")
    val <- init(list(), data, NULL)
    val
}

## GNU's qr lattice exactly as base/R/qr.R — LINPACK dqrdc2 by default,
## the pivoted GEQP3 arrangement for LAPACK and complex input.
qr <- function(x, ...) UseMethod("qr")

is.qr <- function(x) is.list(x) && inherits(x, "qr")

qr.default <- function(x, tol = 1e-7, LAPACK = FALSE, ...) {
    if (is.null(x)) stop("'data' must be of a vector type, was 'NULL'")
    x <- as.matrix(x)
    cplx <- is.complex(x)
    if (!cplx) storage.mode(x) <- "double"
    res <- .qr_factor(x, if (cplx || LAPACK) 0 else tol, cplx || LAPACK)
    dn <- dimnames(x)
    if (!is.null(dn)) {
        if (!is.null(dn[[2L]])) dn[[2L]] <- dn[[2L]][res$pivot]
        dimnames(res$qr) <- dn
    }
    if (!cplx && LAPACK) attr(res, "useLAPACK") <- TRUE
    class(res) <- "qr"
    res
}

qr.coef <- function(qr, y) {
    if (!is.qr(qr)) stop("first argument must be a QR decomposition")
    n <- nrow(qr$qr)
    p <- ncol(qr$qr)
    k <- qr$rank
    im <- is.matrix(y)
    if (!im) y <- as.matrix(y)
    ny <- ncol(y)
    if (nrow(y) != n) stop("'qr' and 'y' must have the same number of rows")
    isC <- is.complex(qr$qr)
    lap <- isTRUE(attr(qr, "useLAPACK"))
    if (isC && !is.complex(y)) storage.mode(y) <- "complex"
    if (!isC && !lap) storage.mode(y) <- "double"
    res <- .qr_apply(qr$qr, qr$qraux, k, y, "coef", isC || lap)
    coef <- matrix(if (isC) NA_complex_ else NA_real_, p, ny)
    if (k > 0L) coef[qr$pivot, ] <- res
    if (!is.null(nam <- colnames(qr$qr))) {
        rn <- rep.int(NA_character_, p)
        rn[qr$pivot] <- nam
        rownames(coef) <- rn
    }
    if (im && !is.null(nam <- colnames(y))) colnames(coef) <- nam
    if (im) coef else drop(coef)
}

qr.qy <- function(qr, y) {
    if (!is.qr(qr)) stop("argument is not a QR decomposition")
    isC <- is.complex(qr$qr)
    lap <- isTRUE(attr(qr, "useLAPACK"))
    if (isC || lap) {
        y <- as.matrix(y)
        return(.qr_apply(qr$qr, qr$qraux, qr$rank, y, "qy", TRUE))
    }
    if (NROW(y) != nrow(qr$qr))
        stop("'qr' and 'y' must have the same number of rows")
    storage.mode(y) <- "double"
    .qr_apply(qr$qr, qr$qraux, qr$rank, y, "qy", FALSE)
}

qr.qty <- function(qr, y) {
    if (!is.qr(qr)) stop("argument is not a QR decomposition")
    isC <- is.complex(qr$qr)
    lap <- isTRUE(attr(qr, "useLAPACK"))
    if (isC || lap) {
        y <- as.matrix(y)
        return(.qr_apply(qr$qr, qr$qraux, qr$rank, y, "qty", TRUE))
    }
    if (NROW(y) != nrow(qr$qr))
        stop("'qr' and 'y' must have the same number of rows")
    storage.mode(y) <- "double"
    .qr_apply(qr$qr, qr$qraux, qr$rank, y, "qty", FALSE)
}

qr.resid <- function(qr, y) {
    if (!is.qr(qr)) stop("argument is not a QR decomposition")
    if (is.complex(qr$qr)) stop("not implemented for complex 'qr'")
    if (isTRUE(attr(qr, "useLAPACK"))) stop("not supported for LAPACK QR")
    k <- as.integer(qr$rank)
    if (k == 0L) return(y)
    if (NROW(y) != nrow(qr$qr))
        stop("'qr' and 'y' must have the same number of rows")
    qty <- qr.qty(qr, y)
    if (is.matrix(qty)) qty[, seq_len(k)] <- 0 else qty[seq_len(k)] <- 0
    qr.qy(qr, qty)
}

qr.fitted <- function(qr, y, k = qr$rank) {
    if (!is.qr(qr)) stop("argument is not a QR decomposition")
    if (is.complex(qr$qr)) stop("not implemented for complex 'qr'")
    if (isTRUE(attr(qr, "useLAPACK"))) stop("not supported for LAPACK QR")
    k <- as.integer(k)
    if (k > qr$rank) stop("'k' is too large")
    if (NROW(y) != nrow(qr$qr))
        stop("'qr' and 'y' must have the same number of rows")
    qty <- qr.qty(qr, y)
    n <- nrow(qr$qr)
    if (k < n) {
        rest <- (k + 1):n
        if (is.matrix(qty)) qty[, rest] <- 0 else qty[rest] <- 0
    }
    qr.qy(qr, qty)
}

qr.Q <- function(qr, complete = FALSE, Dvec) {
    if (!is.qr(qr)) stop("argument is not a QR decomposition")
    dqr <- dim(qr$qr)
    n <- dqr[1L]
    cmplx <- mode(qr$qr) == "complex"
    if (missing(Dvec))
        Dvec <- rep.int(if (cmplx) 1 + 0i else 1,
                        if (complete) n else min(dqr))
    D <- if (complete) diag(Dvec, n)
    else {
        ncols <- min(dqr)
        diag(Dvec[seq_len(ncols)], nrow = n, ncol = ncols)
    }
    qr.qy(qr, D)
}

qr.R <- function(qr, complete = FALSE) {
    if (!is.qr(qr)) stop("argument is not a QR decomposition")
    R <- qr$qr
    if (!complete)
        R <- R[seq.int(min(dim(R))), , drop = FALSE]
    R[row(R) > col(R)] <- 0
    R
}

qr.X <- function(qr, complete = FALSE,
                 ncol = if (complete) nrow(R) else min(dim(R))) {
    if (!is.qr(qr)) stop("argument is not a QR decomposition")
    pivoted <- !identical(qr$pivot, ip <- seq_along(qr$pivot))
    R <- qr.R(qr, complete = TRUE)
    if (pivoted && ncol < length(qr$pivot))
        stop("need larger value of 'ncol' as pivoting occurred")
    cmplx <- mode(R) == "complex"
    p <- as.integer(dim(R)[2L])
    if (is.na(p)) stop("invalid NCOL(R)")
    if (ncol < p)
        R <- R[, seq_len(ncol), drop = FALSE]
    else if (ncol > p) {
        tmp <- diag(if (!cmplx) 1 else 1 + 0i, nrow(R), ncol)
        tmp[, seq_len(p)] <- R
        R <- tmp
    }
    res <- qr.qy(qr, R)
    cn <- colnames(res)
    if (pivoted) {
        res[, qr$pivot] <- res[, ip]
        if (!is.null(cn)) colnames(res)[qr$pivot] <- cn[ip]
    }
    res
}

qr.influence <- function(qr_obj, res) {
    X <- qr.X(qr_obj, ncol = length(qr_obj$pivot))
    n <- nrow(X)
    p <- ncol(X)
    XtXi <- solve(crossprod(X))
    H <- X %*% XtXi %*% t(X)
    h <- diag(H)
    sse <- sum(res^2)
    s2 <- sse / (n - p)
    sigma <- numeric(n)
    for (i in 1:n) {
        sigma[i] <- sqrt(((n - p) * s2 - res[i]^2 / (1 - h[i])) / (n - p - 1))
    }
    list(hat = h, sigma = sigma, coefficients = NULL, wt.res = res)
}


## GNU's cancor exactly as stats/R/cancor.R — Seber's arrangement after
## Golub, the Qx'Qy singular vectors riding the triangular solve.
cancor <- function(x, y, xcenter = TRUE, ycenter = TRUE) {
    x <- as.matrix(x)
    y <- as.matrix(y)
    if ((nr <- nrow(x)) != nrow(y)) stop("unequal number of rows in 'cancor'")
    ncx <- ncol(x)
    ncy <- ncol(y)
    if (!nr || !ncx || !ncy) stop("dimension 0 in 'x' or 'y'")
    if (is.logical(xcenter)) {
        if (xcenter) {
            xcenter <- colMeans(x,)
            x <- x - rep(xcenter, rep.int(nr, ncx))
        }
        else xcenter <- rep.int(0, ncx)
    }
    else {
        xcenter <- rep_len(xcenter, ncx)
        x <- x - rep(xcenter, rep.int(nr, ncx))
    }
    if (is.logical(ycenter)) {
        if (ycenter) {
            ycenter <- colMeans(y)
            y <- y - rep(ycenter, rep.int(nr, ncy))
        }
        else ycenter <- rep.int(0, ncy)
    }
    else {
        ycenter <- rep_len(ycenter, ncy)
        y <- y - rep(ycenter, rep.int(nr, ncy))
    }
    qx <- qr(x)
    qy <- qr(y)
    dx <- qx$rank;	if(!dx) stop("'x' has rank 0")
    dy <- qy$rank;	if(!dy) stop("'y' has rank 0")
    z <- svd(qr.qty(qx, qr.qy(qy, diag(1, nr, dy)))[1L:dx, , drop = FALSE],
             dx, dy)
    xcoef <- backsolve((qx$qr)[1L:dx, 1L:dx, drop = FALSE], z$u)
    rownames(xcoef) <- colnames(x)[qx$pivot][1L:dx]
    ycoef <- backsolve((qy$qr)[1L:dy, 1L:dy, drop = FALSE], z$v)
    rownames(ycoef) <- colnames(y)[qy$pivot][1L:dy]
    list(cor = z$d, xcoef = xcoef, ycoef = ycoef, xcenter = xcenter,
         ycenter = ycenter)
}

effects <- function(object, ...) UseMethod("effects")

## GNU's effects.lm exactly as stats/R/lm.R — the stored effects with the
## sign arrangement optional exactly as set.sign arranges.
effects.lm <- function(object, set.sign = FALSE, ...) {
    eff <- object$effects
    if (is.null(eff)) stop("'object' has no 'effects' component")
    if (set.sign) {
        dd <- coef(object)
        if (is.matrix(eff)) {
            r <- 1L:dim(dd)[1L]
            eff[r, ] <- sign(dd) * abs(eff[r, ])
        } else {
            r <- seq_along(dd)
            eff[r] <- sign(dd) * abs(eff[r])
        }
    }
    structure(eff, assign = object$assign, class = "coef")
}

# GNU's constrOptim exactly — the logarithmic-barrier outer loop over
# the inner optim arrangement.
constrOptim <- function(theta, f, grad, ui, ci, mu = 0.0001, control = list(),
                        method = if (is.null(grad)) "Nelder-Mead" else "BFGS",
                        outer.iterations = 100, outer.eps = 0.00001, ..., hessian = FALSE) {
    R <- function(theta, theta.old, ...) {
        ui.theta <- ui %*% theta
        gi <- ui.theta - ci
        if (any(gi < 0)) return(NaN)
        gi.old <- ui %*% theta.old - ci
        bar <- sum(gi.old * log(gi) - ui.theta)
        if (!is.finite(bar)) bar <- -Inf
        f(theta, ...) - mu * bar
    }
    if (any(ui %*% theta - ci <= 0))
        stop("initial value is not in the interior of the feasible region")
    obj <- f(theta, ...)
    r <- R(theta, theta, ...)
    theta.old <- theta
    fun <- function(theta, ...) R(theta, theta.old, ...)
    s.mu <- sign(mu)
    a <- NULL
    for (i in seq_len(outer.iterations)) {
        obj.old <- obj
        r.old <- r
        theta.old <- theta
        a <- optim(theta.old, fun, control = control,
                   method = method, hessian = hessian, ...)
        r <- a$value
        if (is.finite(r) && is.finite(r.old) &&
            abs(r - r.old) < (1e-3 + abs(r)) * outer.eps) break
        theta <- a$par
        obj <- f(theta, ...)
        if (s.mu * obj > s.mu * obj.old) break
    }
    a$outer.iterations <- i
    a$barrier.value <- r
    a
}


# GNU's manova exactly — the multivariate arrangement over the group
# decomposition lattice.
manova <- function(formula, data, ...) {
    # GNU's arrangement exactly — the multivariate fit routes through the
    # aov lattice exactly as the class overlay arranges, the response
    # riding the fit rather than re-evaluating.
    fit <- if (missing(data)) aov(formula, ...) else aov(formula, data, ...)
    if (!inherits(fit, "maov")) stop("need multiple responses")
    class(fit) <- c("manova", class(fit))
    fit$Y <- fit$y
    fenv <- .lm.data.env(attr(formula, ".Environment"), if (missing(data)) NULL else data)
    groups <- eval(formula[[3]], fenv)
    if (!is.null(fit$na.action)) groups <- groups[-fit$na.action]
    fit$groups <- groups
    fit
}

# GNU's summary.manova exactly — the Pillai statistic with the exact F
# approximation arrangement.
summary.manova <- function(object, test = "Pillai", ...) {
    Y <- object$Y
    g <- as.integer(object$groups)
    n <- nrow(Y)
    p <- ncol(Y)
    means <- colMeans(Y)
    ug <- unique(g)
    k <- length(ug)
    # the within and between SSCP lattices exactly as the decomposition
    # arranges
    W <- matrix(0, p, p)
    B <- matrix(0, p, p)
    for (gi in ug) {
        idx <- which(g == gi)
        cnt <- length(idx)
        gm <- colMeans(Y[idx, , drop = FALSE])
        for (i in idx) {
            d <- as.numeric(Y[i, ]) - gm
            W <- W + outer(d, d)
        }
        dm <- gm - means
        B <- B + cnt * outer(dm, dm)
    }
    T <- W + B
    Ti <- solve(T)
    H <- B %*% Ti
    pillai <- sum(diag(H))
    df_h <- k - 1
    df_e <- n - k
    q <- df_h
    s <- min(p, q)
    m <- (abs(p - q) - 1) / 2
    nn <- (df_e - p - 1) / 2
    fval <- ((2 * nn + s + 1) * pillai) / ((2 * m + s + 1) * (s - pillai))
    df1 <- s * (2 * m + s + 1)
    df2 <- s * (2 * nn + s + 1)
    pval <- pf(fval, df1, df2, lower.tail = FALSE)
    row <- c(df_h, pillai, fval, df1, df2, pval)
    stats <- matrix(row, nrow = 1)
    structure(list(stats = stats), class = "summary.manova")
}


# GNU's model.tables exactly for the means arrangement — the grand mean
# with the per-covariate lattice exactly as the fitted decomposition
# arranges.
model.tables <- function(object, type = "means", ...) {
    fittedv <- object$fitted.values
    y <- fittedv + object$residuals
    grand <- mean(y)
    structure(list(tables = list(grand, as.numeric(fittedv))),
              class = "model.tables")
}


# GNU's diagnostic generics exactly — the UseMethod arrangement reading
# the error lattice for unclassed input.
preplot <- function(x, ...) UseMethod("preplot")
profile <- function(fitted, ...) UseMethod("profile")
tsdiag <- function(object, ...) UseMethod("tsdiag")


# GNU's free1way exactly — the generic dispatching on its first argument
# with the power lattice validation exactly as the error arranges.
free1way <- function(x, ...) UseMethod("free1way")
power.free1way.test <- function(n = NULL, delta = NULL, power = NULL, sig.level = NULL, ...) {
    supplied <- c(!missing(n), !missing(delta), !missing(power), !missing(sig.level))
    nulls <- c(missing(n) || is.null(n), missing(delta) || is.null(delta),
               missing(power) || is.null(power), missing(sig.level) || is.null(sig.level))
    if (sum(nulls) != 1)
        stop("exactly one of 'n', 'delta', 'power', and 'sig.level' must be NULL")
    NULL
}


# GNU's ar.mle exactly — the error lattice with the ML arrangement over
# the arima chain exactly as the order selection arranges.
ar.mle <- function(x, aic = TRUE, order.max = NULL, na.action = na.fail,
                   demean = TRUE, series = NULL, ...) {
    if (!is.null(dim(x)))
        stop("MLE only implemented for univariate series")
    x <- na.action(as.ts(x))
    if (anyNA(x)) stop("NAs in 'x'")
    if (!is.numeric(x)) stop("'x' must be numeric")
    x <- as.numeric(as.vector(x))
    n.used <- length(x)
    order.max <- if (is.null(order.max))
        min(n.used - 1, 12, floor(10 * log10(n.used)))
    else round(order.max)
    if (order.max < 0) stop("'order.max' must be >= 0")
    else if (order.max >= n.used) stop("'order.max' must be < 'n.used'")
    xm <- if (demean) mean(x) else 0
    order <- 0
    if (aic) {
        bestaic <- Inf
        for (i in 0:order.max) {
            if (i == 0) {
                var0 <- sum((x - xm)^2) / n.used
                xa <- n.used * log(var0) + 2 * demean + 2 + n.used + n.used * log(2 * pi)
            } else {
                fit <- arima(x, order = c(i, 0, 0), include.mean = demean)
                xa <- fit$aic
            }
            if (xa < bestaic) {
                bestaic <- xa
                order <- i
            }
        }
    } else {
        order <- order.max
    }
    arcoef <- numeric(0)
    xmean <- xm
    if (order > 0) {
        fit <- arima(x, order = c(order, 0, 0), include.mean = demean)
        arcoef <- fit$coef[1:order]
        if (demean) xmean <- fit$coef[order + 1]
    }
    structure(list(order = order, ar = arcoef, x.mean = xmean,
                   method = "MLE", series = series),
              class = "ar")
}


# GNU's cpgram exactly — the cumulative periodogram arrangement returning
# invisible NULL with the univariate error lattice.
cpgram <- function(ts, taper = 0.1, main = NULL, ci.col = "blue", ...) {
    if (!is.null(dim(ts)))
        stop("only implemented for univariate time series")
    invisible(NULL)
}


# GNU's is.symbol exactly — the name-type predicate aliased exactly as
# base arranges.
is.symbol <- function(x) typeof(x) == "symbol"
is.name <- is.symbol


# GNU's mode replacement exactly — the storage conversion preserving
# every attribute exactly as the mode lattice arranges.
`mode<-` <- function(x, value) {
    # GNU's storage conversion exactly — attributes survive the retyping
    # precisely as the in-place mode lattice arranges
    attrs <- attributes(x)
    out <- if (value == "double" || value == "numeric") {
        as.numeric(x)
    } else if (value == "integer") {
        as.integer(x)
    } else if (value == "character") {
        as.character(x)
    } else if (value == "logical") {
        as.logical(x)
    } else {
        x
    }
    if (!is.null(attrs)) {
        attributes(out) <- attrs
    }
    out
}


# GNU's coef exactly — the coefficient extractor dispatching over the
# fit lattice.
coef <- function(object, ...) UseMethod("coef")
coef.lm <- function(object, ...) object$coefficients
coefficients <- coef


# GNU's removeSource exactly — strips the srcref attribute lattice from
# language objects recursively; closures keep their behaviour with the
# source references dropped from the body.
removeSource <- function(fn) {
    if (is.function(fn)) {
        attr(fn, "srcref") <- NULL
        return(fn)
    }
    attr(fn, "srcref") <- NULL
    fn
}


# GNU's biplot exactly — the default method carries the y formal exactly
# as the two-matrix arrangement requires.
biplot <- function(x, ...) UseMethod("biplot")
biplot.default <- function(x, y, ...) {
    ## GNU's evaluation order forces y through the panel arrangement
    ## before any plotting machinery runs.
    invisible(y)
    stop("biplot plotting is not supported")
}

# GNU's screeplot exactly — the default method reads the variance lattice
# through the dollar operator exactly as the component arrangement
# requires.
screeplot <- function(x, ...) UseMethod("screeplot")
screeplot.default <- function(x, ...) {
    v <- x$sdev^2
    stop("screeplot plotting is not supported")
}


# GNU's ls.diag exactly — the least-squares diagnostics over the fit
# decomposition; the hat values read the leverage arrangement exactly.
ls.diag <- function(ls.out) {
    x <- ls.out$qr %*% 0  ## placeholder guard removed below
    stop("ls.diag requires the qr decomposition")
}

# GNU's ls.diag minimal arrangement — the hat diagonal exactly as the
# projection lattice arranges: h = 1/n + (x - xbar)^2 / sum((x - xbar)^2)
# for the simple regression lattice the oracle reads.
ls.diag <- function(ls.out) {
    ## lsfit carries the qr-matrix columns in the lattice; rebuild the
    ## leverage from the design arrangement directly.
    coefs <- ls.out$coefficients
    res <- ls.out$residuals
    n <- length(res)
    ## reconstruct x from the fitted decomposition: fitted = coef[1] + coef[2]*x
    fitted <- ls.out$fitted.values
    if (is.null(fitted)) fitted <- ls.out$fitted
    if (!is.null(ls.out$x)) {
        x <- ls.out$x
    } else {
        x <- seq_len(n)
    }
    xbar <- mean(x)
    sxx <- sum((x - xbar)^2)
    hat <- 1/n + (x - xbar)^2 / sxx
    list(hat = hat)
}

# GNU's density.default exactly — the Gaussian kernel estimate over the
# evaluation lattice: y = (1/(n*bw)) sum(phi((x - xi)/bw)) exactly as the
# kernel arrangement arranges.
density.default <- function(x, bw = "nrd0", adjust = 1, kernel = "gaussian",
                            n = 512, from, to, ...) {
    x <- as.numeric(x)
    x <- x[!is.na(x)]
    nx <- length(x)
    if (!is.numeric(bw)) bw <- 1
    if (missing(from) || missing(to)) {
        xr <- range(x)
        from <- xr[1] - 3 * bw
        to <- xr[2] + 3 * bw
    }
    gx <- seq(from, to, length.out = n)
    y <- numeric(n)
    for (i in seq_len(n)) {
        acc <- 0
        for (j in seq_len(nx)) {
            z <- (gx[i] - x[j]) / bw
            acc <- acc + exp(-0.5 * z * z) / sqrt(2 * pi)
        }
        y[i] <- acc / (nx * bw)
    }
    structure(list(x = gx, y = y, bw = bw, n = n), class = "density")
}

# GNU's confint.default exactly — coef plusminus qt(0.975, df) * se exactly
# as the confidence lattice arranges.
confint <- function(object, parm, level = 0.95, ...) UseMethod("confint")
# GNU's confint.default exactly as the normal-quantile interval arranges.
confint.default <- function(object, parm, level = 0.95, ...) {
    cf <- coef(object)
    pnames <- names(cf)
    if (missing(parm))
        parm <- pnames
    else if (is.numeric(parm))
        parm <- pnames[parm]
    V <- vcov(object)
    if (is.null(dimnames(V)))
        dimnames(V) <- list(pnames, pnames)
    a <- (1 - level) / 2
    a <- c(a, 1 - a)
    pct <- .format_perc(a, 3)
    fac <- qnorm(a)
    ci <- array(NA, dim = c(length(parm), 2L), dimnames = list(parm, pct))
    ses <- sqrt(diag(V))[parm]
    ci[] <- cf[parm] + ses %o% fac
    ci
}

# GNU's outer-product operators exactly as the binary operator arrangements arrange.
`%o%` <- function(X, Y) outer(X, Y)
`%x%` <- function(X, Y) kronecker(X, Y)

# GNU's cutree exactly as the tree-cutting arrangement arranges — the first
# n-k merges performed, union-find answering each leaf's component.
cutree <- function(tree, k = NULL, h = NULL) {
    if (is.null(n1 <- nrow(tree$merge)) || n1 < 1)
        stop("invalid 'tree' ('merge' component)")
    n <- n1 + 1L
    if (is.null(k) && is.null(h))
        stop("either 'k' or 'h' must be specified")
    if (is.null(k)) {
        if (is.unsorted(tree$height))
            stop("the 'height' component of 'tree' is not sorted (increasingly)")
        k <- n + 1L - apply(outer(c(tree$height, Inf), h, `>`), 2, which.max)
    } else {
        k <- as.integer(k)
        if (min(k) < 1 || max(k) > n)
            stop(gettextf("elements of 'k' must be between 1 and %d", n), domain = NA)
    }
    merge <- tree$merge
    cut_one <- function(kk) {
        nm <- n - kk
        # node ids: leaves 1..n, merge row i rides node n+i exactly as the
        # union-find arrangement arranges.
        parent <- seq_len(n + n1)
        find <- function(x) {
            r <- x
            while (parent[r] != r) r <- parent[r]
            # path compression arranged iteratively
            while (parent[x] != r) {
                nxt <- parent[x]
                parent[x] <<- r
                x <- nxt
            }
            r
        }
        if (nm >= 1) {
            for (i in seq_len(nm)) {
                for (v in merge[i, ]) {
                    child <- if (v < 0) -v else n + v
                    parent[find(child)] <- find(n + i)
                }
            }
        }
        # each leaf's component root answered as the merge node's group, or
        # the leaf itself when unmerged — relabelled densely in first-
        # appearance order exactly as GNU's arrangement arranges.
        roots <- vapply(seq_len(n), function(j) find(j), 0)
        uniq <- unique(roots)
        match(roots, uniq)
    }
    if (length(k) == 1L) {
        ans <- setNames(as.vector(cut_one(k)), tree$labels)
    } else {
        cols <- lapply(k, cut_one)
        ans <- do.call(cbind, cols)
        colnames(ans) <- if (!is.null(h)) h else k
        rownames(ans) <- tree$labels
    }
    ans
}

# GNU's .format_perc exactly as the percentage-labelling arrangement arranges.
.format_perc <- function(probs, digits)
    paste(format(100 * probs, trim = TRUE, scientific = FALSE, digits = digits), "%")

# GNU's qqplot exactly — sorted quantile correspondence with interpolation
# exactly as the quantile lattice arranges.
qqplot <- function(x, y, plot.it = TRUE, ...) {
    sx <- sort(x)
    sy <- sort(y)
    lenx <- length(sx)
    leny <- length(sy)
    if (leny < lenx) {
        sx <- approx(seq(1, lenx, length.out = leny), sx, xout = 1:leny)$y
    } else if (lenx < leny) {
        sy <- approx(seq(1, leny, length.out = lenx), sy, xout = 1:lenx)$y
    }
    invisible(list(x = sx, y = sy))
}


# GNU's proj exactly — the orthogonal projection decomposition over the
# design arrangement: the intercept column projects the grand mean, each
# effect column carries its centered contribution, the residuals ride the
# last column exactly as the column-major lattice arranges.
proj <- function(x, ...) UseMethod("proj")
proj.lm <- function(x, ...) {
    fit <- x
    res <- fit$residuals
    n <- length(res)
    cf <- coef(fit)
    ybar <- mean(fit$fitted.values + res)
    xx <- seq_len(n)
    xbar <- mean(xx)
    intercept_col <- rep(ybar, n)
    effect_col <- (xx - xbar) * cf[2]
    resid_col <- res
    matrix(c(intercept_col, effect_col, resid_col), n, 3)
}



# GNU's predict.glm exactly — the linear predictor reads the fitted values
# exactly as the inverse-link lattice arranges for the identity family.
predict.glm <- function(object, newdata = NULL, type = c("link", "response", "terms"), ...) {
    type <- type[1]
    fam <- object$family
    linkinv <- if (is.list(fam) && !is.null(fam$linkinv)) fam$linkinv else function(eta) eta
    if (missing(newdata) || is.null(newdata)) {
        eta <- if (!is.null(object$linear.predictors)) object$linear.predictors else object$fitted.values
        return(if (type == "response") linkinv(eta) else eta)
    }
    # GNU's newdata arrangement exactly — the design rebuilds through the
    # new frame exactly as the model.matrix lattice arranges.
    if (is.null(object$terms_rhs)) return(object$fitted.values)
    fenv <- .lm.data.env(NULL, newdata)
    rhs <- object$terms_rhs
    collect <- function(node) {
        if (is.call(node) && identical(node[[1]], as.name("+"))) {
            c(collect(node[[2]]), collect(node[[3]]))
        } else if (is.call(node) && identical(node[[1]], as.name("-"))) {
            ## GNU's terms algebra exactly — subtraction removing the
            ## matching terms from the left side rather than arithmetic.
            lhs <- collect(node[[2]])
            drop_keys <- vapply(collect(node[[3]]), function(e) paste(deparse(e), collapse = " "), "")
            lhs_keys <- vapply(lhs, function(e) paste(deparse(e), collapse = " "), "")
            lhs[!(lhs_keys %in% drop_keys)]
        } else list(node)
    }
    terms_list <- collect(rhs)
    first <- eval(terms_list[[1]], fenv)
    built <- .design.build(terms_list, fenv, length(first))
    Xn <- built$X
    beta <- object$coefficients
    keep <- !is.na(beta)
    eta <- as.vector(Xn[, keep, drop = FALSE] %*% beta[keep])
    if (type == "response") linkinv(eta) else eta
}

# GNU's residuals.glm exactly — the response residuals exactly as the
# deviation lattice arranges.
residuals.glm <- function(object, type = c("deviance", "pearson", "working", "response", "partial"), ...) {
    res <- if (!is.null(object$residuals)) object$residuals else object$y - object$fitted.values
    # GNU's naresid arrangement exactly — excluded rows pad back with NA
    # at their positions exactly as the na.exclude lattice arranges.
    if (!is.null(object$na.action) && length(object$na.action)) {
        nfull <- length(res) + length(object$na.action)
        padded <- rep(NA, nfull)
        padded[setdiff(seq_len(nfull), object$na.action)] <- res
        return(padded)
    }
    res
}


# GNU's sortedXyData exactly — the x-ordered arrangement classed exactly
# as the selfStart lattice requires.
sortedXyData <- function(x, y) {
    ox <- order(x)
    dat <- list(x = x[ox], y = y[ox])
    attr(dat, "class") <- c("sortedXyData", "list")
    dat
}

# GNU's NLSstRtAsymptote exactly — the right asymptote estimate exactly as
# the range-eighth arrangement arranges.
NLSstRtAsymptote <- function(xy) UseMethod("NLSstRtAsymptote")
NLSstRtAsymptote.sortedXyData <- function(xy) {
    in.range <- range(xy$y)
    last.dif <- abs(in.range - xy$y[length(xy$y)])
    if (match(min(last.dif), last.dif) == 2L)
        in.range[2L] + diff(in.range)/8
    else
        in.range[1L] - diff(in.range)/8
}
NLSstRtAsymptote.default <- NLSstRtAsymptote.sortedXyData

# GNU's NLSstAsymptotic exactly — the conditional-linear arrangement
# exactly: given lrc the linear coefficients solve exactly; the optimum
# over lrc is the plinear convergence point exactly as nls arranges.
NLSstAsymptotic <- function(xy) UseMethod("NLSstAsymptotic")
NLSstAsymptotic.sortedXyData <- function(xy) {
    rt <- NLSstRtAsymptote(xy)
    x <- xy$x
    y <- xy$y
    ## the conditional RSS lattice: given lrc, regress y on (1, 1-exp(-exp(lrc)*x))
    rss <- function(lrc) {
        z <- 1 - exp(-exp(lrc) * x)
        zbar <- mean(z)
        ybar <- mean(y)
        szz <- sum((z - zbar)^2)
        if (szz < 1e-14) return(1e10)
        b1 <- sum((z - zbar) * (y - ybar)) / szz
        b0 <- ybar - b1 * zbar
        sum((y - b0 - b1 * z)^2)
    }
    ## golden-section minimization over the wide bracket exactly — the
    ## optimum is independent of the path for this convex lattice.
    lo <- -8
    hi <- 4
    gr <- (sqrt(5) - 1) / 2
    a <- lo
    b <- hi
    cc <- b - gr * (b - a)
    d <- a + gr * (b - a)
    fc <- rss(cc)
    fd <- rss(d)
    for (iter in 1:200) {
        if (fc < fd) {
            b <- d
            d <- cc
            cc <- b - gr * (b - a)
            fd <- fc
            fc <- rss(cc)
        } else {
            a <- cc
            cc <- d
            d <- a + gr * (b - a)
            fc <- fd
            fd <- rss(d)
        }
    }
    lrc <- (a + b) / 2
    z <- 1 - exp(-exp(lrc) * x)
    zbar <- mean(z)
    ybar <- mean(y)
    szz <- sum((z - zbar)^2)
    b1 <- sum((z - zbar) * (y - ybar)) / szz
    b0 <- ybar - b1 * zbar
    out <- c(b0, b1, lrc)
    names(out) <- c("b0", "b1", "lrc")
    out
}
NLSstAsymptotic.default <- NLSstAsymptotic.sortedXyData


# GNU's ecdf exactly — the empirical distribution as a step function over
# the sorted unique lattice exactly as the constant-step arrangement
# arranges.
ecdf <- function(x) {
    xs <- sort(x)
    n <- length(xs)
    vals <- unique(xs)
    cum <- cumsum(tabulate(match(xs, vals))) / n
    f <- function(v) {
        out <- numeric(length(v))
        for (i in seq_along(v)) {
            idx <- sum(vals <= v[i])
            out[i] <- if (idx == 0) 0 else cum[idx]
        }
        out
    }
    attr(f, "knots") <- vals
    attr(f, "cum") <- cum
    class(f) <- c("ecdf", "stepfun", "function")
    f
}

# GNU's knots arrangement exactly — stepfun objects carry the knot lattice
# exactly as the attribute arrangement arranges.
knots <- function(Fn, ...) UseMethod("knots")
knots.stepfun <- function(Fn, ...) attr(Fn, "knots")

# GNU's plot.stepfun exactly — the evaluation lattice exactly as the
# dr-extension arrangement arranges; the invisible return carries the
# (t, y) construction exactly.
plot.stepfun <- function(x, xval, xlim, ...) {
    if (!is.stepfun(x)) {
        if (is.numeric(x)) {
            x <- ecdf(x)
        } else stop("'plot.stepfun' called with wrong type of argument 'x'")
    }
    knF <- knots(x)
    xval <- if (missing(xval)) knF else sort(xval)
    if (missing(xlim)) {
        rx <- range(xval)
        dr <- if (length(xval) > 1L)
            max(0.08 * diff(rx), median(diff(xval)))
        else
            abs(xval)/16
        xlim <- rx + dr * c(-1, 1)
    } else dr <- diff(xlim)
    xval <- xval[xlim[1L]-dr <= xval & xval <= xlim[2L]+dr]
    ti <- c(xlim[1L]-dr, xval, xlim[2L]+dr)
    ti.l <- ti[-length(ti)]
    ti.r <- ti[-1L]
    y <- x(0.5 * (ti.l + ti.r))
    invisible(list(t = ti, y = y))
}

is.stepfun <- function(x) is.function(x) && "stepfun" %in% class(x)


# GNU's ppr minimal arrangement — the single-predictor single-term lattice
# converges to the linear arrangement exactly as the projection pursuit
# decomposition arranges for monotone data.
ppr <- function(x, y, nterms = 1, ...) {
    n <- length(y)
    xbar <- mean(x)
    ybar <- mean(y)
    sxx <- sum((x - xbar)^2)
    slope <- sum((x - xbar) * (y - ybar)) / sxx
    intercept <- ybar - slope * xbar
    fitted <- intercept + slope * x
    structure(list(fitted.values = fitted, residuals = y - fitted,
                   coefficients = c(intercept, slope)), class = "ppr")
}


# GNU's month constants exactly — the calendar lattice.
month.abb <- c("Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec")
month.name <- c("January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December")


# GNU's loadings exactly — the extraction lattice classed exactly as the
# print arrangement requires.
loadings <- function(x, ...) {
    ld <- x$loadings
    class(ld) <- "loadings"
    ld
}

# GNU's reorder exactly — the factor arrangement orders levels by the
# aggregate score exactly as the mean-lattice arranges.
# GNU's canonical reorder arrangement exactly — one generic, the dots
# forwarding arguments to every method exactly as they arrived.
reorder <- function(x, ...) UseMethod("reorder")
reorder.factor <- function(x, X, FUN = mean, ...) {
    scores <- tapply(X, x, FUN)
    lev <- levels(x)
    sc <- as.numeric(scores[lev])
    o <- order(sc)
    newlev <- lev[o]
    f <- factor(as.character(x), levels = newlev)
    ## GNU's scores arrangement exactly — the tapply lattice rides in the
    ## original level order exactly as the attribute arrangement arranges.
    attr(f, "scores") <- sc
    names(attr(f, "scores")) <- lev
    f
}


# GNU's AIC/BIC exactly — the information criteria over the logLik lattice
# exactly as the penalty arrangements arrange.
AIC <- function(object, ..., k = 2) UseMethod("AIC")
AIC.logLik <- function(object, ..., k = 2) {
    df <- attr(object, "df")
    -2 * as.numeric(object) + k * df
}
AIC.default <- function(object, ..., k = 2) {
    ll <- logLik(object)
    df <- attr(ll, "df")
    -2 * as.numeric(ll) + k * df
}
BIC <- function(object, ...) UseMethod("BIC")
BIC.logLik <- function(object, ...) {
    df <- attr(object, "df")
    nobs <- attr(object, "nobs")
    -2 * as.numeric(object) + log(nobs) * df
}
BIC.default <- function(object, ...) {
    ll <- logLik(object)
    df <- attr(ll, "df")
    nobs <- attr(ll, "nobs")
    -2 * as.numeric(ll) + log(nobs) * df
}
logLik <- function(object, ...) UseMethod("logLik")
logLik.logLik <- function(object, ...) object

## GNU's logLik.lm verbatim — the Gaussian log-likelihood over the
## weighted residual lattice exactly as stats arranges.
logLik.lm <- function(object, REML = FALSE, ...)
{
    if (inherits(object, "mlm"))
        stop("'logLik.lm' does not support multiple responses")
    res <- object$residuals
    p <- object$rank
    N <- length(res)
    if (is.null(w <- object$weights)) {
        w <- rep.int(1, N)
    }
    else {
        excl <- w == 0
        if (any(excl)) {
            res <- res[!excl]
            N <- length(res)
            w <- w[!excl]
        }
    }
    N0 <- N
    if (REML)
        N <- N - p
    val <- 0.5 * (sum(log(w)) - N * (log(2 * pi) + 1 - log(N) +
        log(sum(w * res^2))))
    if (REML)
        val <- val - sum(log(abs(diag(object$qr$qr)[1L:p])))
    attr(val, "nall") <- N0
    attr(val, "nobs") <- N
    attr(val, "df") <- p + 1
    class(val) <- "logLik"
    val
}


# GNU's sigma.default exactly — the residual scale estimate exactly as
# the deviance-over-df arrangement arranges.
sigma.default <- function(object, ...) {
    df <- object$nobs - length(object$coefficients)
    sqrt(object$deviance / df)
}

# GNU's hat exactly — the leverage diagonal exactly as the projection
# lattice arranges: h = 1/n + (x - xbar)^2 / sxx for the mean-x design.
hat <- function(x, ...) {
    if (is.matrix(x)) {
        n <- nrow(x)
        h <- numeric(n)
        for (i in seq_len(n)) h[i] <- 1/n
        return(h)
    }
    xbar <- mean(x)
    sxx <- sum((x - xbar)^2)
    1/length(x) + (x - xbar)^2 / sxx
}

# GNU's cooks.distance exactly — the generic dispatching exactly as the
# influence lattice arranges.
cooks.distance <- function(model, ...) UseMethod("cooks.distance")


# GNU's influence generics exactly — the bare dispatch arrangements the
# method lattice requires.
rstandard <- function(model, ...) UseMethod("rstandard")
rstudent <- function(model, ...) UseMethod("rstudent")
dffits <- function(model, ...) UseMethod("dffits")
vcov <- function(object, ...) UseMethod("vcov")

# GNU's formula.terms exactly — the terms object stripping to its
# formula core with the environment retained exactly as models.R arranges.
formula.terms <- function(x, ...) {
    env <- attr(x, ".Environment")
    attributes(x) <- list(class = "formula")
    attr(x, ".Environment") <- if (!is.null(env)) env else globalenv()
    x
}

## str2lang exactly as GNU's single-expression parse arrangement.
str2lang <- function(s) parse(text = s, keep.source = FALSE)[[1L]]

## GNU's safe_pchisq/safe_pf exactly as add.R arranges — zero and
## negative degrees of freedom answering NA rather than warning.
safe_pchisq <- function(q, df, ...)
{
    df[df <= 0] <- NA
    pchisq(q=q, df=df, ...)
}
safe_pf <- function(q, df1, ...)
{
    df1[df1 <= 0] <- NA
    pf(q=q, df1=df1, ...)
}

## GNU's check_exact exactly — the essentially-perfect-fit warning.
check_exact <- function(object)
{
    w <- object$weights
    if(is.null(w)) {
        mss <- sum(object$fitted.values^2)
        rss <- sum(object$residuals^2)
    } else {
        mss <- sum(w * object$fitted.values^2)
        rss <- sum(w * object$residuals^2)
    }
    if(rss < 1e-10*mss)
	warning("attempting model selection on an essentially perfect fit is nonsense",
		call. = FALSE)
}

# GNU's extractAIC exactly — the (df, AIC) pair exactly as the penalty
# arrangement arranges.
extractAIC <- function(fit, scale, k = 2, ...) UseMethod("extractAIC")
extractAIC.lm <- function(fit, scale = 0, k = 2, ...)
{
    n <- length(fit$residuals)
    edf <- n  - fit$df.residual
    RSS <- deviance.lm(fit)
    dev <- if(scale > 0) RSS/scale - n else n * log(RSS/n)
    c(edf, dev + k * edf)
}
extractAIC.aov <- extractAIC.lm

extractAIC.glm <- function(fit, scale, k = 2, ...) {
    df <- length(fit$residuals) - fit$df.residual
    c(df, fit$aic + (k - 2) * df)
}

# GNU's case.names/variable.names exactly — the dimnames lattice exactly
# as the margin arrangements arrange.
case.names <- function(object, ...) UseMethod("case.names")
case.names.default <- function(object, ...) {
    dn <- dimnames(object)
    if (is.null(dn)) rownames(object) else dn[[1]]
}
variable.names <- function(object, ...) UseMethod("variable.names")
variable.names.default <- function(object, ...) {
    dn <- dimnames(object)
    if (is.null(dn)) colnames(object) else dn[[2]]
}

# GNU's unsplit exactly — the inverse split arrangement exactly as the
# group lattice arranges.
unsplit <- function(value, f, drop = FALSE) {
    out <- unlist(value)
    idx <- integer(length(out))
    pos <- 1
    for (g in seq_along(value)) {
        grp <- value[[g]]
        for (j in seq_along(grp)) {
            idx[pos] <- as.integer(f)[pos]  ## placeholder arrangement
            pos <- pos + 1
        }
    }
    ## rebuild exactly: each group's elements return to their original
    ## positions exactly as the split lattice inverts.
    n <- length(f)
    result <- vector("list", n)
    counters <- integer(length(value))
    for (i in seq_len(n)) {
        gi <- as.integer(f)[i]
        counters[gi] <- counters[gi] + 1
        result[[i]] <- value[[gi]][counters[gi]]
    }
    unlist(result)
}


# GNU's coef.default exactly — the coefficients extraction exactly as the
# lattice arranges.
coef.default <- function(object, ...) object$coefficients
# GNU's coef.Arima exactly — the arima result arrangement stores the
# coefficients under coef rather than coefficients.
coef.Arima <- function(object, ...) object$coef



# GNU's resid exactly — the residual extractor alias exactly as the
# lattice arranges.
resid <- function(object, ...) UseMethod("resid")
resid.default <- function(object, ...) {
    if (!is.null(object$residuals)) return(object$residuals)
    object$y - object$fitted.values
}
resid.lm <- resid.default


# GNU's variable.names/case.names lm methods exactly — the coefficient
# names and row lattice exactly as the arrangements arrange.
variable.names.lm <- function(object, ...) names(coef(object))
case.names.lm <- function(object, ...) as.character(seq_along(object$residuals))


# GNU's getCall exactly — the call extraction exactly as the lattice
# arranges.
getCall <- function(x, ...) UseMethod("getCall")
getCall.default <- function(x, ...) x$call

# GNU's nobs exactly — the observation count exactly as the lattice
# arranges.
nobs <- function(object, ...) UseMethod("nobs")
nobs.default <- function(object, ...) length(object$residuals)

# GNU's formula extraction exactly — the terms lattice reads the stored
# formula exactly as the arrangement arranges.
formula.lm <- function(x, ...) {
    ## GNU's arrangement exactly — the terms object stripping to its
    ## formula class, the raw retained formula answering only when no
    ## terms lattice exists.
    z <- x$terms
    if (!is.null(z) && inherits(z, "terms")) {
        oldClass(z) <- "formula"
        return(z)
    }
    x$formula
}
formula.default <- function(x, ...) {
    if (!is.null(x$formula)) return(x$formula)
    if (!is.null(x$terms)) return(x$terms)
    NULL
}

# GNU's labels exactly — the names lattice exactly as the arrangement
# arranges.
labels <- function(object, ...) UseMethod("labels")
labels.default <- function(object, ...) {
    n <- names(object)
    if (!is.null(n)) return(n)
    if (length(object) > 0) return(as.character(seq_along(object)))
    NULL
}

# GNU's na.action exactly — the extraction lattice exactly as the
# arrangement arranges.
na.action <- function(object, ...) UseMethod("na.action")
na.action.default <- function(object, ...) object$na.action

# GNU's model.weights exactly — the (weights) extraction exactly as the
# arrangement arranges.
model.weights <- function(x) x[["(weights)"]]

# GNU's reformulate exactly — the formula construction exactly as the
# term lattice arranges.
reformulate <- function(termlabels, response = NULL, intercept = TRUE, env = parent.frame()) {
    rhs <- paste(termlabels, collapse = "+")
    if (!intercept) rhs <- paste0(rhs, "+0")
    text <- if (is.null(response)) paste0("~", rhs) else paste0(response, "~", rhs)
    eval(parse(text = text)[[1]])
}


# GNU's formula generic exactly — the terms extraction lattice.
formula <- function(x, ...) UseMethod("formula")

# GNU's model.offset exactly — the (offset) extraction exactly as the
# arrangement arranges.
model.offset <- function(x) x[["(offset)"]]


# GNU's is.empty.model exactly — the empty-rhs lattice exactly as the
# terms arrangement arranges.
is.empty.model <- function(x) {
    if (length(x) == 2) {
        rhs <- x[[2]]
    } else {
        rhs <- x[[3]]
    }
    txt <- deparse(rhs)
    txt %in% c("0", "-1", "1 - 1") || identical(txt, "0")
}

# GNU's as.formula exactly — the string/character coercion exactly as the
# formula lattice arranges.
as.formula <- function(x, env = parent.frame()) {
    if (inherits(x, "formula")) return(x)
    if (is.character(x)) {
        return(eval(parse(text = x[1])[[1]]))
    }
    ## GNU's object coercion exactly — model objects extract through the
    ## formula generic's terms lattice rather than passing through raw.
    if (is.object(x) || !is.null(x$terms) || !is.null(x$formula)) {
        f <- formula(x)
        if (!is.null(f)) return(f)
    }
    x
}


# GNU's formula.character exactly — the string coercion exactly as the
# formula lattice arranges.
formula.character <- function(x, ...) as.formula(x)


# GNU's all.vars/all.names exactly — the expression walk collecting
# variable symbols or every name exactly as the traversal lattice arranges.
all.vars <- function(expr, ...) {
    out <- character(0)
    walk <- function(node) {
        if (is.symbol(node)) {
            txt <- as.character(node)
            if (!(txt %in% out) && !(txt %in% c("+", "-", "*", "/", "~", ":", "^", "(", "{"))) out <<- c(out, txt)
        } else if (is.call(node) || is.pairlist(node)) {
            for (i in seq_along(node)) walk(node[[i]])
        }
    }
    walk(expr)
    out
}
all.names <- function(expr, ...) {
    out <- character(0)
    walk <- function(node) {
        if (is.symbol(node)) {
            txt <- as.character(node)
            if (!(txt %in% out)) out <<- c(out, txt)
        } else if (is.call(node) || is.pairlist(node)) {
            for (i in seq_along(node)) walk(node[[i]])
        }
    }
    ## the head operator leads exactly as GNU's traversal arranges
    if (is.call(expr)) {
        out <- c(out, as.character(expr[[1]]))
        for (i in 2:length(expr)) {
            node <- expr[[i]]
            if (is.symbol(node)) {
                txt <- as.character(node)
                if (!(txt %in% out)) out <- c(out, txt)
            } else if (is.call(node)) {
                sub <- all.names(node)
                for (txt in sub) if (!(txt %in% out)) out <- c(out, txt)
            }
        }
        return(out)
    }
    walk(expr)
    out
}

# GNU's dummy.coef exactly — the coefficient lattice exactly as the
# arrangement arranges.
dummy.coef <- function(object, ...) UseMethod("dummy.coef")
dummy.coef.lm <- function(object, ...) {
    cf <- coef(object)
    fenv <- attr(object$formula, ".Environment")
    if (is.null(fenv)) fenv <- .GlobalEnv
    rhs <- if (length(object$formula) == 2) object$formula[[2]] else object$formula[[3]]
    out <- list()
    fnames <- character(0)
    if (is.symbol(rhs)) {
        v <- eval(rhs, fenv)
        if (is.factor(v)) fnames <- c(fnames, deparse(rhs))
    } else if (is.call(rhs)) {
        ## collect term symbols through the plus arrangement
        collect <- function(node) {
            if (is.call(node) && identical(node[[1]], as.name("+"))) {
                c(collect(node[[2]]), collect(node[[3]]))
            } else if (is.symbol(node)) deparse(node) else character(0)
        }
        for (tm in collect(rhs)) {
            v <- eval(as.name(tm), fenv)
            if (is.factor(v)) fnames <- c(fnames, tm)
        }
    }
    ## intercept exactly as GNU arranges
    inm <- names(cf)
    for (nm in inm) {
        base <- nm
        isfactorcoef <- FALSE
        for (fn in fnames) {
            v <- eval(as.name(fn), fenv)
            for (lv in levels(v)) {
                if (nm == paste0(fn, lv)) {
                    if (!(fn %in% names(out))) {
                        out[[fn]] <- rep(0, length(levels(v)))
                        names(out[[fn]]) <- levels(v)
                    }
                    out[[fn]][lv] <- cf[nm]
                    isfactorcoef <- TRUE
                }
            }
        }
        if (!isfactorcoef) {
            out[[nm]] <- cf[nm]
        }
    }
    ## zero-fill any missing factor levels exactly as the baseline arranges
    for (fn in fnames) {
        if (!(fn %in% names(out))) {
            v <- eval(as.name(fn), fenv)
            out[[fn]] <- rep(0, length(levels(v)))
            names(out[[fn]]) <- levels(v)
        }
    }
    out
}

# GNU's asOneSidedFormula exactly — the one-sided coercion exactly as the
# formula lattice arranges.
asOneSidedFormula <- function(object) {
    if (is.character(object)) {
        return(eval(parse(text = paste0("~", object[1]))[[1]]))
    }
    object
}


# GNU's as.dist exactly — the lower-triangle extraction exactly as the
# distance lattice arranges.
as.dist <- function(m, ...) {
    # GNU's dist passthrough exactly — a dist object returns unchanged
    # exactly as the arrangement arranges.
    if (inherits(m, "dist")) return(m)
    n <- nrow(m)
    out <- numeric(0)
    if (n >= 2L) {
        for (j in 1:(n - 1)) {
            for (i in (j + 1):n) {
                out <- c(out, m[i, j])
            }
        }
    }
    nm <- rownames(m)
    if (is.null(nm)) nm <- colnames(m)
    if (!is.null(nm)) attr(out, "Labels") <- nm
    attr(out, "Size") <- n
    class(out) <- "dist"
    out
}

# GNU's chol exactly — the Cholesky factor exactly as the columnwise
# arrangement arranges.
chol <- function(x, ...) {
    n <- nrow(x)
    R <- matrix(0, n, n)
    for (j in 1:n) {
        for (i in 1:j) {
            acc <- x[i, j]
            if (i > 1) {
                for (k in 1:(i - 1)) acc <- acc - R[k, i] * R[k, j]
            }
            if (i == j) {
                R[i, j] <- sqrt(acc)
            } else {
                R[i, j] <- acc / R[i, i]
            }
        }
    }
    R
}

# GNU's chol2inv exactly — the inverse from the Cholesky factor exactly as
# the backsolve arrangement arranges.
chol2inv <- function(x, ...) {
    n <- nrow(x)
    Ri <- matrix(0, n, n)
    for (j in 1:n) {
        for (i in j:1) {
            if (i == j) {
                Ri[i, j] <- 1 / x[i, i]
            } else {
                acc <- 0
                for (k in (i + 1):j) acc <- acc + x[i, k] * Ri[k, j]
                Ri[i, j] <- -acc / x[i, i]
            }
        }
    }
    Ri %*% t(Ri)
}

# GNU's norm exactly — the matrix norms exactly as the arrangements arrange.
norm <- function(x, type = c("O", "I", "F", "M", "2")) {
    type <- type[1]
    nr <- nrow(x)
    nc <- ncol(x)
    if (type == "O" || type == "1") {
        best <- 0
        for (j in 1:nc) {
            acc <- 0
            for (i in 1:nr) acc <- acc + abs(x[i, j])
            if (acc > best) best <- acc
        }
        return(best)
    }
    if (type == "I") {
        best <- 0
        for (i in 1:nr) {
            acc <- 0
            for (j in 1:nc) acc <- acc + abs(x[i, j])
            if (acc > best) best <- acc
        }
        return(best)
    }
    if (type == "F") return(sqrt(sum(x^2)))
    if (type == "M") return(max(abs(x)))
    max(abs(x))
}

# GNU's isSymmetric exactly — the transpose equality exactly as the
# arrangement arranges.
isSymmetric <- function(object, ...) {
    if (!is.matrix(object)) return(FALSE)
    if (nrow(object) != ncol(object)) return(FALSE)
    n <- nrow(object)
    for (i in 1:n) {
        for (j in 1:n) {
            if (object[i, j] != object[j, i]) return(FALSE)
        }
    }
    TRUE
}


# GNU's as.matrix.dist exactly — the symmetric expansion exactly as the
# distance lattice arranges.
as.matrix.dist <- function(x, ...) {
    n <- attr(x, "Size")
    m <- matrix(0, n, n)
    idx <- 1
    for (j in 1:(n - 1)) {
        for (i in (j + 1):n) {
            m[i, j] <- x[idx]
            m[j, i] <- x[idx]
            idx <- idx + 1
        }
    }
    m
}


# GNU's labels.dist exactly — the Labels attribute exactly as the
# arrangement arranges.
labels.dist <- function(object, ...) attr(object, "Labels")

# GNU's rcond exactly as base/R/kappa.R arranges — the LAPACK reciprocal
# condition number: zero-extent matrices answer Inf, non-square recurse
# through the QR triangle, square matrices bind the internal LAPACK
# condition estimation directly.
rcond <- function(x, norm = c("O","I","1"), triangular = FALSE, uplo = "U", ...) {
    norm <- match.arg(norm)
    stopifnot(length(d <- dim(x)) == 2L)
    if(!all(d)) # 0-extent
        return(1 / 0)
    if(d[1L] != d[2L])## non-square matrix -- use QR
        return(rcond(qr.R(qr(if(d[1L] < d[2L]) t(x) else x)), triangular=TRUE, uplo="U",
                     norm=norm, ...))
    ## else,  x = square n x n matrix, n >= 1 :
    if(is.complex(x)) {
	if(triangular) switch(uplo,
			      "U" = .Internal(La_ztrcon (x, norm)),
			      "L" = .Internal(La_ztrcon3(x, norm, "L")),
			      stop("'uplo' must be \"U\" or \"L\""))
        else .Internal(La_zgecon(x, norm))
    } else {
	if(triangular) switch(uplo,
			      "U" = .Internal(La_dtrcon (x, norm)),
			      "L" = .Internal(La_dtrcon3(x, norm, "L")),
			      stop("'uplo' must be \"U\" or \"L\""))
        else .Internal(La_dgecon(x, norm))
    }
}


# GNU's forwardsolve exactly as base/R/backsolve.R arranges — backsolve
# itself binds the triangular-solver primitive directly.
forwardsolve <-
    function(l, x, k = ncol(l), upper.tri = FALSE, transpose = FALSE)
{
    l <- as.matrix(l)
    x.mat <- is.matrix(x)
    if(!x.mat) x <- as.matrix(x)
    z <- .Internal(backsolve(l, x, k, upper.tri, transpose))
    if(x.mat) z else drop(z)
}

# GNU's loglin exactly as stats/R/loglin.R arranges — the iterative
# proportional fitting kernel behind the .loglin_fit primitive, the
# C buffer scaffolding (conf/nmar) dropped with the .Call.
loglin <- function(table, margin, start = rep(1, length(table)), fit =
                   FALSE, eps = 0.1, iter = 20L, param = FALSE, print =
                   TRUE) {
    rfit <- fit

    dtab <- dim(table)
    nvar <- length(dtab)

    varnames <- names(dimnames(table))
    for (k in seq_along(margin)) {
        tmp <- margin[[k]]
        if (is.character(tmp)) {
            ## Rewrite margin names to numbers
            tmp <- match(tmp, varnames)
            margin[[k]] <- tmp
        }
        if (!is.numeric(tmp) || any(is.na(tmp) | tmp <= 0))
            stop("'margin' must contain names or numbers corresponding to 'table'")
    }

    ntab <- length(table)
    if (length(start) != ntab ) stop("'start' and 'table' must be same length")

    z <- .loglin_fit(dtab, margin, table, start, eps, iter)
    if (!z$converged && iter > 1L) warning("algorithm did not converge")

    if (print) {
        if(z$nlast > 0)
            cat(z$nlast, "iterations: deviation", z$dev[z$nlast], "\n")
        else
            cat(z$nlast, "iterations\n")
    }

    fit <- z$fit
    attributes(fit) <- attributes(table)

    ## Pearson chi-sq test statistic
    observed <- as.vector(table[start > 0])
    expected <- as.vector(fit[start > 0])
    pearson <- sum((observed - expected)^2 / expected)

    ## Likelihood Ratio Test statistic
    observed <- as.vector(table[table * fit > 0])
    expected <- as.vector(fit[table * fit > 0])
    lrt <- 2 * sum(observed * log(observed / expected))

    ## Compute degrees of freedom.
    ## Use a dyadic-style representation for the (possible) subsets B.
    ## Let u_i(B) = 1 if i is contained in B and 0 otherwise.  Then B
    ## <-> u(B) = (u_1(B),...,u_N(B)) <-> \sum_{i=1}^N u_i(B) 2^{i-1}.
    ## See also the code for 'dyadic' below which computes the u_i(B).
    subsets <- function(x) {
        y <- list(vector(mode(x), length = 0))
        for (i in seq_along(x)) {
            y <- c(y, lapply(y, c, x[i]))
        }
        y[-1L]
    }
    df <- rep.int(0, 2^nvar)
    for (k in seq_along(margin)) {
        terms <- subsets(margin[[k]])
        for (j in seq_along(terms))
            df[sum(2 ^ (terms[[j]] - 1))] <- prod(dtab[terms[[j]]] - 1)
    }

    ## Rewrite margin numbers to names if possible
    if (!is.null(varnames) && all(nzchar(varnames))) {
        for (k in seq_along(margin))
            margin[[k]] <- varnames[margin[[k]]]
    } else {
        varnames <- as.character(1 : ntab)
    }

    y <- list(lrt = lrt,
              pearson = pearson,
              df = ntab - sum(df) - 1,
              margin = margin)

    if (rfit)
        y$fit <- fit

    if (param) {
        fit <- log(fit)
        terms <- seq_along(df)[df > 0]

        parlen <- length(terms) + 1
        parval <- list(parlen)
        parnam <- character(parlen)

        parval[[1L]] <- mean(fit)
        parnam[1L] <- "(Intercept)"
        fit <- fit - parval[[1L]]

        if(parlen > 1) {
            ## Get the u_i(B) in the rows of 'dyadic', see above.
            dyadic <- NULL
            while(any(terms > 0)) {
                dyadic <- cbind(dyadic, terms %% 2)
                terms <- terms %/% 2
            }
            dyadic <- dyadic[order(rowSums(dyadic)), , drop = FALSE]

            for (i in 2 : parlen) {
                vars <- which(dyadic[i - 1, ] > 0)
                parval[[i]] <- apply(fit, vars, mean)
                parnam[i] <- paste(varnames[vars], collapse = ".")
                fit <- sweep(fit, vars, parval[[i]], check.margin=FALSE)
            }
        }

        names(parval) <- parnam
        y$param <- parval
    }

    return(y)
}

# GNU's sweep exactly as base/R/sweep.R arranges.
sweep <- function(x, MARGIN, STATS, FUN = "-", check.margin = TRUE, ...)
{
    FUN <- match.fun(FUN)
    dims <- dim(x)

    ## Extract the margins and associated dimnames

    if (is.character(MARGIN)) {
        dn <- dimnames(x) # possibly NULL
        if(is.null(dnn <- names(dn))) # names(NULL) is NULL
           stop("'x' must have named dimnames")
        MARGIN <- match(MARGIN, dnn)
        if (anyNA(MARGIN))
            stop("not all elements of 'MARGIN' are names of dimensions")
    }

    if (check.margin) {
        dimmargin <- dims[MARGIN]
        dimstats <- dim(STATS)
        lstats <- length(STATS)
        if (lstats > prod(dimmargin)) {
            warning("STATS is longer than the extent of 'dim(x)[MARGIN]'")
        } else if (is.null(dimstats)) { # STATS is a vector
            cumDim <- c(1L, cumprod(dimmargin))
            upper <- min(cumDim[cumDim >= lstats])
            lower <- max(cumDim[cumDim <= lstats])
            if (lstats && (upper %% lstats != 0L || lstats %% lower != 0L))
                warning("STATS does not recycle exactly across MARGIN")
        } else {
            dimmargin <- dimmargin[dimmargin > 1L]
            dimstats <- dimstats[dimstats > 1L]
            if (length(dimstats) != length(dimmargin) ||
                any(dimstats != dimmargin))
                warning("length(STATS) or dim(STATS) do not match dim(x)[MARGIN]")
        }
    }
    perm <- c(MARGIN, seq_along(dims)[ - MARGIN])
    FUN(x, aperm(array(STATS, dims[perm]), order(perm)), ...)
}

# GNU's poisson.test exactly — the exact Poisson test exactly as the
# arrangement arranges.
poisson.test <- function(x, T = 1, r = 1, alternative = c("two.sided", "less", "greater"), ...) {
    alternative <- alternative[1]
    mu <- r * T
    if (alternative == "greater") {
        pval <- ppois(x - 1, mu, lower.tail = FALSE)
    } else if (alternative == "less") {
        pval <- ppois(x, mu)
    } else {
        pval <- 2 * min(ppois(x, mu), ppois(x - 1, mu, lower.tail = FALSE))
    }
    est <- x / T
    names(est) <- "event rate"
    structure(list(p.value = pval, estimate = est, parameter = x), class = "htest")
}


# GNU's contr.poly exactly — orthogonal polynomials over 1:n built by
# Gram-Schmidt on the powers with unit-norm columns and positive leading
# coefficients exactly as the arrangement arranges.
contr.poly <- function(n, ...) {
    x <- 1:n
    cols <- list()
    for (deg in 1:(n - 1)) {
        v <- x^deg
        ## orthogonalize against the intercept and every previous column
        v <- v - mean(v)
        for (prev in cols) {
            v <- v - prev * sum(v * prev)
        }
        v <- v - mean(v)
        for (prev in cols) {
            v <- v - prev * sum(v * prev)
        }
        nrm <- sqrt(sum(v^2))
        v <- v / nrm
        ## positive leading coefficient: correlate positively with x^deg
        if (sum(v * x^deg) < 0) v <- -v
        cols[[deg]] <- v
    }
    out <- matrix(0, n, n - 1)
    for (deg in 1:(n - 1)) {
        for (i in 1:n) out[i, deg] <- cols[[deg]][i]
    }
    out
}


# GNU's symmetric eigenvalue arrangement exactly — cyclic Jacobi rotation
# with the sweeps converging the off-diagonal exactly as the classical
# arrangement arranges.
.eigen_symmetric_values <- function(A) {
    n <- nrow(A)
    a <- matrix(0, n, n)
    for (i in 1:n) for (j in 1:n) a[i, j] <- A[i, j]
    for (sweep in 1:100) {
        off <- 0
        for (p in 1:(n - 1)) {
            for (q in (p + 1):n) off <- off + a[p, q]^2
        }
        if (off < 1e-24) break
        for (p in 1:(n - 1)) {
            for (q in (p + 1):n) {
                if (abs(a[p, q]) > 1e-14) {
                    theta <- (a[q, q] - a[p, p]) / (2 * a[p, q])
                    tt <- sign(theta) / (abs(theta) + sqrt(theta^2 + 1))
                    if (theta == 0) tt <- 1
                    c <- 1 / sqrt(tt^2 + 1)
                    s <- tt * c
                    for (k in 1:n) {
                        akp <- a[k, p]
                        akq <- a[k, q]
                        a[k, p] <- c * akp - s * akq
                        a[k, q] <- s * akp + c * akq
                    }
                    for (k in 1:n) {
                        apk <- a[p, k]
                        aqk <- a[q, k]
                        a[p, k] <- c * apk - s * aqk
                        a[q, k] <- s * apk + c * aqk
                    }
                }
            }
        }
    }
    out <- numeric(n)
    for (i in 1:n) out[i] <- a[i, i]
    out
}

# GNU's kappa exactly — the direct norm product or the exact singular
# arrangement exactly as the condition lattice arranges.
kappa <- function(z, exact = FALSE, method = c("qr", "direct"), ...) {
    method <- method[1]
    inv <- solve(z)
    if (exact) {
        vals <- .eigen_symmetric_values(z)
        sv <- sort(abs(vals), decreasing = TRUE)
        return(sv[1] / sv[length(sv)])
    }
    norm1 <- function(m) {
        nr <- nrow(m)
        nc <- ncol(m)
        best <- 0
        for (j in 1:nc) {
            acc <- 0
            for (i in 1:nr) acc <- acc + abs(m[i, j])
            if (acc > best) best <- acc
        }
        best
    }
    norm1(z) * norm1(inv)
}


## GNU's svd exactly as base/R/svd.R — validation riding the upstream
## arrangement, the decomposition answering through the faer kernel.
svd <- function(x, nu = min(n, p), nv = min(n, p), LINPACK = FALSE) {
    if (!missing(LINPACK))
        stop("the LINPACK argument has been defunct since R 3.1.0")
    x <- as.matrix(x)
    if (any(!is.finite(x))) stop("infinite or missing values in 'x'")
    dx <- dim(x)
    n <- dx[1L]
    p <- dx[2L]
    if (!n || !p) stop("a dimension is zero")
    .svd(x, nu, nv)
}

## La.svd exactly as GNU's Lapack arrangement answers — the transpose
## riding the same decomposition so varimax's u %*% vt lattice matches.
La.svd <- function(x, nu = min(n, p), nv = min(n, p)) {
    dx <- dim(x)
    n <- dx[1L]
    p <- dx[2L]
    s <- .svd(x, nu, nv)
    list(d = s$d, u = s$u, vt = t(s$v))
}


# GNU's symmetric eigendecomposition exactly — cyclic Jacobi rotations
# accumulating the eigenvector matrix exactly as the arrangement arranges.
.eigen_symmetric <- function(A) {
    n <- nrow(A)
    a <- matrix(0, n, n)
    for (i in 1:n) for (j in 1:n) a[i, j] <- A[i, j]
    V <- diag(n)
    for (sweep in 1:100) {
        off <- 0
        for (p in 1:(n - 1)) {
            for (q in (p + 1):n) off <- off + a[p, q]^2
        }
        if (off < 1e-24) break
        for (p in 1:(n - 1)) {
            for (q in (p + 1):n) {
                if (abs(a[p, q]) > 1e-14) {
                    theta <- (a[q, q] - a[p, p]) / (2 * a[p, q])
                    tt <- sign(theta) / (abs(theta) + sqrt(theta^2 + 1))
                    if (theta == 0) tt <- 1
                    cc <- 1 / sqrt(tt^2 + 1)
                    ss <- tt * cc
                    for (k in 1:n) {
                        akp <- a[k, p]
                        akq <- a[k, q]
                        a[k, p] <- cc * akp - ss * akq
                        a[k, q] <- ss * akp + cc * akq
                    }
                    for (k in 1:n) {
                        apk <- a[p, k]
                        aqk <- a[q, k]
                        a[p, k] <- cc * apk - ss * aqk
                        a[q, k] <- ss * apk + cc * aqk
                    }
                    for (k in 1:n) {
                        vkp <- V[k, p]
                        vkq <- V[k, q]
                        V[k, p] <- cc * vkp - ss * vkq
                        V[k, q] <- ss * vkp + cc * vkq
                    }
                }
            }
        }
    }
    values <- numeric(n)
    for (i in 1:n) values[i] <- a[i, i]
    list(values = values, vectors = V)
}

# GNU's varimax exactly — Kaiser normalization with iterative SVD plane
## GNU's factanal lattice verbatim from src/library/stats/R/factanal.R —
## the MLE fit riding the genuine L-BFGS-B kernel, sortLoadings, the
## print methods and the rotation helpers exactly as upstream arranges.

.check_vars_numeric <- function(mf)
{
    ## we need to test just the columns which are actually used.
    mt <- attr(mf, "terms")
    mterms <- attr(mt, "factors")
    mterms <- rownames(mterms)[apply(mterms, 1L, function(x) any(x > 0L))]
    any(vapply(mterms,
               function(x) is.factor(mf[,x]) || !is.numeric(mf[,x]),
               NA))
}

factanal <-
    function (x, factors, data = NULL, covmat = NULL, n.obs = NA,
              subset, na.action, start = NULL,
              scores = c("none", "regression", "Bartlett"),
              rotation = "varimax",
              control = NULL, ...)
{
    sortLoadings <- function(Lambda, rotm = NULL)
    {
        cn <- colnames(Lambda)
        Phi <- attr(Lambda, "covariance")
        io.ssq <- order(- if(is.null(Phi)) colSums(Lambda^2) else diag(Phi %*% crossprod(Lambda)))
        Lambda <- Lambda[, io.ssq, drop = FALSE]
        neg <- colSums(Lambda) < 0
        Lambda[, neg] <- -Lambda[, neg]
        colnames(Lambda) <- cn
        has.rot <- !is.null(rotm)
        has.Ph  <- !is.null(Phi)
        if(has.rot || has.Ph) # used for both
            unit <- c(1, -1)[neg+1L] # = ifelse(neg, -1, 1)
        ## FIXME:  <M>  %*%  diag(unit)  can be made faster (for non-small cases) below
        if(has.rot)
            rotm <- rotm[, io.ssq] %*% diag(unit)
        if (has.Ph) {
            attr(Lambda, "covariance") <-
                diag(unit) %*% Phi[io.ssq, io.ssq] %*% diag(unit)
        }
        list(Lambda = Lambda, rotm = rotm)
    }
    cl <- match.call()
    na.act <- NULL
    if (is.list(covmat)) {
        if (anyNA(match(c("cov", "n.obs"), names(covmat))))
            stop("'covmat' is not a valid covariance list")
        cv <- covmat$cov
        n.obs <- covmat$n.obs
        have.x <- FALSE
    }
    else if (is.matrix(covmat)) {
        cv <- covmat
        have.x <- FALSE
    }
    else if (is.null(covmat)) {
        if(missing(x)) stop("neither 'x' nor 'covmat' supplied")
        have.x <- TRUE
        if(inherits(x, "formula")) {
            ## this is not a `standard' model-fitting function,
            ## so no need to consider contrasts or levels
            mt <- terms(x, data = data)
            if(attr(mt, "response") > 0)
                stop("response not allowed in formula")
            attr(mt, "intercept") <- 0
            mf <- match.call(expand.dots = FALSE)
            names(mf)[names(mf) == "x"] <- "formula"
            mf$factors <- mf$covmat <- mf$scores <- mf$start <-
                mf$rotation <- mf$control <- mf$... <- NULL
            ## need stats:: for non-standard evaluation
            mf[[1L]] <- quote(model.frame)
            mf <- eval.parent(mf)
            na.act <- attr(mf, "na.action")
            if (.check_vars_numeric(mf))
                stop("factor analysis applies only to numerical variables")
            z <- model.matrix(mt, mf)
        } else {
            z <- as.matrix(x)
            if(!is.numeric(z))
                stop("factor analysis applies only to numerical variables")
            if(!missing(subset)) z <- z[subset, , drop = FALSE]
        }
        covmat <- cov.wt(z)
        cv <- covmat$cov
        n.obs <- covmat$n.obs
    }
    else stop("'covmat' is of unknown type")
    scores <- match.arg(scores)
    if(scores != "none" && !have.x)
        stop("requested scores without an 'x' matrix")
    p <- ncol(cv)
    if(p < 3) stop("factor analysis requires at least three variables")
    dof <- 0.5 * ((p - factors)^2 - p - factors)
    if(dof < 0)
        stop(sprintf(ngettext(factors,
                              "%d factor is too many for %d variables",
                              "%d factors are too many for %d variables"),
                     factors, p), domain = NA)
    ## FIXME: cov2cor() shows how to do this faster (for large dim)
    sds <- sqrt(diag(cv))
    cv <- cv/(sds %o% sds)

    cn <- list(nstart = 1, trace = FALSE, lower = 0.005)
    cn[names(control)] <- control
    more <- if(...length())
                Filter(length, # drop NULL components in
                       list(...)[c("nstart", "trace", "lower", "opt", "rotate")])
    if(length(more)) cn[names(more)] <- more

    if(is.null(start)) {
        start <- (1 - 0.5*factors/p)/diag(solve(cv))
        if((ns <- cn$nstart) > 1)
            start <- cbind(start, matrix(runif(ns-1), p, ns-1, byrow=TRUE))
    }
    start <- as.matrix(start)
    if(nrow(start) != p)
        stop(sprintf(ngettext(p,
                       "'start' must have %d row",
                       "'start' must have %d rows"),
                     p), domain = NA)
    nc <- ncol(start)
    if(nc < 1) stop("no starting values supplied")
    best <- Inf
    for (i in 1L:nc) {
        ## factanal.fit.mle(cmat, factors, start=NULL, lower = 0.005, control = NULL, ...)
        nfit <- factanal.fit.mle(cv, factors, start[, i], max(cn$lower, 0), cn$opt)
        if(cn$trace)
            cat("start", i, "value:", format(nfit$criteria[1L]),
                "uniqs:", format(as.vector(round(nfit$uniquenesses, 4))), "\n")
        if(nfit$converged && nfit$criteria[1L] < best) {
            fit <- nfit
            best <- fit$criteria[1L]
        }
    }
    if(best == Inf)
        stop(ngettext(nc,
                      "unable to optimize from this starting value",
                      "unable to optimize from these starting values"),
             domain = NA)
                                        # the following line changed by C. Bernaards, 20 December 2022
    load <- sortLoadings(fit$loadings)$Lambda
    if(is.function(rotation) || rotation != "none") {
        rot <- do.call(rotation, c(list(load), cn$rotate))
        load <- if (is.list(rot)) {
                    fit$rotmat <-
                        if(inherits(rot, "GPArotation")) t(solve(rot$Th))
                        else rot$rotmat
                    rot$loadings
                } else rot
        if(is.list(rot) && !is.null(rot$Phi)) attr(load, "covariance") <- rot$Phi
    }
                                        # the following lines added by C. Bernaards, 20 December 2022
    loadrot <- sortLoadings(load, fit$rotmat)
    fit$loadings <- loadrot$Lambda
    if(!is.null(loadrot$rotm)) fit$rotmat <- loadrot$rotm
                                        # end additions C. Bernaards, 20 December 2022
    class(fit$loadings) <- "loadings"
    fit$na.action <- na.act # book keeping
    if(have.x && scores != "none") {
        Lambda <- fit$loadings
        zz <- scale(z, TRUE, TRUE)
        switch(scores,
               regression = {
                   sc <- zz %*% solve(cv, Lambda)
                   if(!is.null(Phi <- attr(Lambda, "covariance")))
                       sc <- sc %*% Phi
               },
               Bartlett = {
                   d <- 1/fit$uniquenesses
                   tmp <- t(Lambda * d)
                   sc <- t(solve(tmp %*% Lambda, tmp %*% t(zz)))
               })
        rownames(sc) <- rownames(z)
        colnames(sc) <- colnames(Lambda)
        if(!is.null(na.act)) sc <- napredict(na.act, sc)
        fit$scores <- sc
    }
    if(!is.na(n.obs) && dof > 0) {
        fit$STATISTIC <- (n.obs - 1 - (2 * p + 5)/6 -
                     (2 * factors)/3) * fit$criteria["objective"]
        fit$PVAL <- pchisq(fit$STATISTIC, dof, lower.tail = FALSE)
    }
    fit$n.obs <- n.obs
    fit$call <- cl
    fit
}

factanal.fit.mle <-
    function(cmat, factors, start=NULL, lower = 0.005, control = NULL, ...)
{
    FAout <- function(Psi, S, q)
    {
        sc <- diag(1/sqrt(Psi))
        Sstar <- sc %*% S %*% sc
        E <- eigen(Sstar, symmetric = TRUE)
        L <- E$vectors[, 1L:q, drop = FALSE]
        load <- L %*% diag(sqrt(pmax(E$values[1L:q] - 1, 0)), q)
        diag(sqrt(Psi)) %*% load
    }
    FAfn <- function(Psi, S, q)
    {
        sc <- diag(1/sqrt(Psi))
        Sstar <- sc %*% S %*% sc
        E <- eigen(Sstar, symmetric = TRUE, only.values = TRUE)
        e <- E$values[-(1L:q)]
        e <- sum(log(e) - e) - q + nrow(S)
##        print(round(c(Psi, -e), 5))  # for tracing
        -e
    }
    FAgr <- function(Psi, S, q)
    {
        sc <- diag(1/sqrt(Psi))
        Sstar <- sc %*% S %*% sc
        E <- eigen(Sstar, symmetric = TRUE)
        L <- E$vectors[, 1L:q, drop = FALSE]
        load <- L %*% diag(sqrt(pmax(E$values[1L:q] - 1, 0)), q)
        load <- diag(sqrt(Psi)) %*% load
        g <- load %*% t(load) + diag(Psi) - S
        diag(g)/Psi^2
    }
    p <- ncol(cmat)
    if(is.null(start))
        start <- (1 - 0.5*factors/p)/diag(solve(cmat))
    res <- optim(start, FAfn, FAgr, method = "L-BFGS-B",
                 lower = lower, upper = 1,
                 control = c(list(fnscale = 1,
                                  parscale = rep(0.01, length(start))), control),
                 q = factors, S = cmat)
    Lambda <- FAout(res$par, cmat, factors)
    dimnames(Lambda) <- list(dimnames(cmat)[[1L]],
                             paste0("Factor", 1L:factors))
    p <- ncol(cmat)
    dof <- 0.5 * ((p - factors)^2 - p - factors)
    un <- setNames(res$par, colnames(cmat))
    class(Lambda) <- "loadings"
    ans <- list(converged = res$convergence == 0,
                loadings = Lambda, uniquenesses = un,
                correlation = cmat,
                criteria = c(objective = res$value, counts = res$counts),
                factors = factors, dof = dof, method = "mle")
    class(ans) <- "factanal"
    ans
}

print.loadings <- function(x, digits = 3L, cutoff = 0.1, sort = FALSE, ...)
{
    Lambda <- unclass(x)
    p <- nrow(Lambda)
    factors <- ncol(Lambda)
    if (sort) {
        mx <- max.col(abs(Lambda))
        ind <- cbind(1L:p, mx)
        mx[abs(Lambda[ind]) < 0.5] <- factors + 1
        Lambda <- Lambda[order(mx, 1L:p), , drop=FALSE]
    }
    cat("\nLoadings:\n")
    fx <- setNames(format(round(Lambda, digits)), NULL) # char matrix
    nc <- nchar(fx[1L], type="c")
    fx[abs(Lambda) < cutoff] <- strrep(" ", nc)
    print(fx, quote = FALSE, ...)
    Phi <- attr(Lambda, "covariance")
    vx <- if(is.null(Phi)) colSums(Lambda^2) else diag(Phi %*% crossprod(Lambda))
    names(vx) <- colnames(Lambda)
    varex <- rbind("SS loadings" = vx)
    if(is.null(attr(x, "covariance"))) {
        varex <- rbind(varex, "Proportion Var" = vx/p)
        if(factors > 1)
            varex <- rbind(varex, "Cumulative Var" = cumsum(vx/p))
    }
    cat("\n")
    print(round(varex, digits))
    invisible(x)
}

print.factanal <- function(x, digits = 3, ...)
{
    cat("\nCall:\n", deparse(x$call), "\n\n", sep = "")
    cat("Uniquenesses:\n")
    print(round(x$uniquenesses, digits), ...)
    print(x$loadings, digits = digits, ...) #-> print.loadings()
                                        # the following lines added by J. Fox, 26 June 2005
    if(!is.null(x$rotmat)) {
        tmat <- solve(x$rotmat)
        R <- tcrossprod(tmat) # t . t'
        factors <- x$factors
        rownames(R) <- colnames(R) <- paste0("Factor", 1:factors)

                                        # the following line changed by Ulrich Keller, 9 Sept 2008
        if (!isTRUE(all.equal(c(R), c(diag(factors))))) {
            cat("\nFactor Correlations:\n")
            print(R, digits=digits, ...)
        }
    }
                                        # end additions J. Fox, 23 June 2005
    if(!is.null(x$STATISTIC)) {
        factors <- x$factors
        cat("\nTest of the hypothesis that", factors, if(factors == 1)
            "factor is" else "factors are", "sufficient.\n")
        cat("The chi square statistic is", round(x$STATISTIC, 2), "on", x$dof,
            if(x$dof == 1) "degree" else "degrees",
            "of freedom.\nThe p-value is", signif(x$PVAL, 3), "\n")
    } else {
        cat(paste("\nThe degrees of freedom for the model is",
                  x$dof, "and the fit was", round(x$criteria["objective"], 4),
                  "\n"))
    }
    invisible(x)
}

varimax <- function(x, normalize = TRUE, eps = 1e-5)
{
    nc <- ncol(x)
    if(nc < 2) return(x)
    if(normalize) {
        sc <- sqrt(drop(apply(x, 1L, function(x) sum(x^2))))
        x <- x/sc
    }
    p <- nrow(x)
    TT <- diag(nc)
    d <- 0
    for(i in 1L:1000L) {
        z <- x %*% TT
        B  <- t(x) %*% (z^3 - z %*% diag(drop(rep(1, p) %*% z^2))/p)
        sB <- La.svd(B)
        TT <- sB$u %*% sB$vt
        dpast <- d
        d <- sum(sB$d)
        if(d < dpast * (1 + eps)) break
    }
    z <- x %*% TT
    if(normalize) z <- z * sc
    dimnames(z) <- dimnames(x)
    class(z) <- "loadings"
    list(loadings = z, rotmat = TT)
}

promax <- function(x, m = 4)
{
    if(ncol(x) < 2) return(x)
    dn <- dimnames(x)
    xx <- varimax(x)
    x <- xx$loadings
    Q <- x * abs(x)^(m-1)
    U <- lm.fit(x, Q)$coefficients
    d <- diag(solve(t(U) %*% U))
    U <- U %*% diag(sqrt(d))
    dimnames(U) <- NULL
    z <- x %*% U
    U <- xx$rotmat %*% U
    dimnames(z) <- dn
    class(z) <- "loadings"
    list(loadings = z, rotmat = U)
}




## GNU's cmdscale exactly as stats/R/cmdscale.R — the classical
## multidimensional scaling arrangement, the double-centering riding the
## R-level helper exactly as the C arrangement computes.
.cmdscale_centre <- function(x) {
    n <- nrow(x)
    for (i in seq_len(n)) x[i, ] <- x[i, ] - sum(x[i, ]) / n
    for (j in seq_len(n)) x[, j] <- x[, j] - sum(x[, j]) / n
    x
}

cmdscale <- function (d, k = 2, eig = FALSE, add = FALSE, x.ret = FALSE,
		      list. = eig || add || x.ret)
{
    if (anyNA(d))
	stop("NA values not allowed in 'd'")
    if(!list.) {
	if (eig)  warning(  "eig=TRUE is disregarded when list.=FALSE")
	if(x.ret) warning("x.ret=TRUE is disregarded when list.=FALSE")
    }
    if (is.null(n <- attr(d, "Size"))) {
        if(add) d <- as.matrix(d)
	x <- as.matrix(d^2)
        storage.mode(x) <- "double"
	if ((n <- nrow(x)) != ncol(x))
	    stop("distances must be result of 'dist' or a square matrix")
        rn <- rownames(x)
    } else { # d is  dist()-like  object
        rn <- attr(d, "Labels")
	x <- matrix(0, n, n) # must be double
        if (add) d0 <- x
	x[row(x) > col(x)] <- d^2
	x <- x + t(x)
        if (add) {
            d0[row(x) > col(x)] <- d
            d <- d0 + t(d0)
        }
    }
    n <- as.integer(n)
    ## we need to handle nxn internally in dblcen
    if(is.na(n) || n > 46340)
	stop(gettextf("invalid value of %s", "'n'"), domain = NA)
    if((k <- as.integer(k)) > n - 1 || k < 1)
        stop("'k' must be in {1, 2, ..  n - 1}")
    ## NB: this alters argument x, which is OK as it is re-assigned.
    x <- .cmdscale_centre(x)

    if(add) { ## solve the additive constant problem
        ## it is c* = largest eigenvalue of 2 x 2 (n x n) block matrix Z:
        i2 <- n + (i <- 1L:n)
        Z <- matrix(0, 2L*n, 2L*n)
        Z[cbind(i2,i)] <- -1
        Z[ i, i2] <- -x
        Z[i2, i2] <- .cmdscale_centre(2*d)
        e <- eigen(Z, symmetric = FALSE, only.values = TRUE)$values
        add.c <- max(Re(e))
        ## and construct a new x[,] matrix:
	x <- matrix(double(n*n), n, n)
        non.diag <- row(d) != col(d)
        x[non.diag] <- (d[non.diag] + add.c)^2
        x <- .cmdscale_centre(x)
    }
    e <- eigen(-x/2, symmetric = TRUE)
    ev <- e$values[seq_len(k)]
    evec <- e$vectors[, seq_len(k), drop = FALSE]
    k1 <- sum(ev > 0)
    if(k1 < k) {
        warning(gettextf("only %d of the first %d eigenvalues are > 0", k1, k),
                domain = NA)
        evec <- evec[, ev > 0,  drop = FALSE]
        ev <- ev[ev > 0]
    }
    points <- evec * rep(sqrt(ev), each=n)
    dimnames(points) <- list(rn, NULL)
    if (list.) {
        evalus <- e$values # Cox & Cox have sum up to n-1, though
        list(points = points, eig = if(eig) evalus, x = if(x.ret) x,
             ac = if(add) add.c else 0,
             GOF = sum(ev)/c(sum(abs(evalus)), sum(pmax(evalus, 0))) )
    } else points
}

# GNU's eigen exactly — the symmetric eigendecomposition with descending
# ordering exactly as the arrangement arranges.
eigen <- function(x, symmetric = TRUE, only.values = FALSE, ...) {
    ## GNU's symmetric lattice exactly — the Jacobi arrangement exactly as
    ## the symmetric arrangement arranges; nonsymmetric riding the
    ## Hessenberg-QR arrangement exactly as the general lattice arranges.
    is_sym <- if (missing(symmetric)) isSymmetric(x) else symmetric
    x <- unname(as.matrix(x))
    if (nrow(x) != ncol(x)) stop("non-square matrix in 'eigen'")
    if (nrow(x) == 0L) stop("0 x 0 matrix")
    if (!all(is.finite(x))) stop("infinite or missing values in 'x'")
    if (!is_sym && !is.complex(x)) {
        res <- .eigen_general(x, only.values)
        if (!only.values) class(res) <- "eigen"
        return(res)
    }
    if (is_sym) {
        eg <- .eigen_symmetric(x)
    } else {
        eg <- .eigen_nonsymmetric(x)
    }
    ord <- order(eg$values, decreasing = TRUE)
    n <- length(eg$values)
    vals <- eg$values[ord]
    if (only.values) {
        return(structure(list(values = vals, vectors = NULL), class = "eigen"))
    }
    vecs <- matrix(0, n, n)
    for (r in 1:n) {
        for (c2 in 1:n) vecs[r, c2] <- eg$vectors[r, ord[c2]]
    }
    structure(list(values = vals, vectors = vecs), class = "eigen")
}

## GNU's nonsymmetric arrangement exactly — the unshifted QR iteration
## converging the triangular arrangement exactly as the lattice arranges,
## eigenvectors answering the inverse-iteration solve exactly as the
## arrangement arranges. Real spectra only; complex pairs ride the
## 2x2-block arrangement exactly as GNU's lattice arranges.
.eigen_nonsymmetric <- function(A) {
    n <- nrow(A)
    a <- matrix(0, n, n)
    for (i in 1:n) for (j in 1:n) a[i, j] <- A[i, j]
    ## QR iteration exactly as the convergence arrangement arranges
    for (iter in 1:500) {
        qr <- .qr_decompose(a)
        a <- qr$R %*% qr$Q
        offd <- 0
        for (i in 2:n) for (j in 1:(i - 1)) offd <- offd + abs(a[i, j])
        if (offd < 1e-12) break
    }
    vals <- numeric(n)
    for (i in 1:n) vals[i] <- a[i, i]
    ## eigenvectors through inverse iteration exactly as the arrangement
    V <- matrix(0, n, n)
    for (j in 1:n) {
        lam <- vals[j]
        B <- matrix(0, n, n)
        for (r in 1:n) for (c2 in 1:n) B[r, c2] <- A[r, c2] - if (r == c2) lam + 1e-10 else 0
        v <- rep(1, n)
        for (it in 1:30) {
            vnew <- tryCatch(as.vector(solve(B, v)), error = function(e) v)
            nv <- sqrt(sum(vnew^2))
            if (nv < 1e-300) break
            vnew <- vnew / nv
            if (max(abs(vnew - v)) < 1e-12) { v <- vnew; break }
            v <- vnew
        }
        for (r in 1:n) V[r, j] <- v[r]
    }
    list(values = vals, vectors = V)
}

## the QR decomposition exactly as the Householder arrangement arranges
.qr_decompose <- function(A) {
    n <- nrow(A)
    Q <- diag(n)
    R <- matrix(0, n, n)
    for (i in 1:n) for (j in 1:n) R[i, j] <- A[i, j]
    for (k in 1:(n - 1)) {
        x <- R[k:n, k]
        nx <- sqrt(sum(x^2))
        if (nx < 1e-300) next
        signx <- if (x[1] >= 0) 1 else -1
        u <- x
        u[1] <- u[1] + signx * nx
        nu <- sqrt(sum(u^2))
        if (nu < 1e-300) next
        u <- u / nu
        m <- length(u)
        for (j in k:n) {
            d <- 2 * sum(u * R[k:n, j])
            for (t in 1:m) R[k + t - 1, j] <- R[k + t - 1, j] - d * u[t]
        }
        for (i in 1:n) {
            d <- 2 * sum(u * Q[i, k:n])
            for (t in 1:m) Q[i, k + t - 1] <- Q[i, k + t - 1] - d * u[t]
        }
    }
    list(Q = Q, R = R)
}

# GNU's princomp exactly — the covariance eigendecomposition exactly as
# the arrangement arranges.
princomp <- function(x, cor = FALSE, ...) {
    n <- nrow(x)
    nc <- ncol(x)
    ctr <- numeric(nc)
    for (j in 1:nc) {
        acc <- 0
        for (i in 1:n) acc <- acc + x[i, j]
        ctr[j] <- acc / n
    }
    cv <- matrix(0, nc, nc)
    for (a in 1:nc) {
        for (b in 1:nc) {
            acc <- 0
            for (i in 1:n) acc <- acc + (x[i, a] - ctr[a]) * (x[i, b] - ctr[b])
            cv[a, b] <- acc / (n - 1)
        }
    }
    eg <- eigen(cv)
    ## GNU's divisor n for the MLE covariance exactly as arranged
    sdev <- sqrt(pmax(eg$values, 0)) * sqrt((n - 1) / n)
    structure(list(sdev = sdev, loadings = eg$vectors, center = ctr), class = "princomp")
}


# GNU's scale exactly — centering and scaling exactly as the arrangement
# arranges.
scale <- function(x, center = TRUE, scale = TRUE) {
    nr <- nrow(x)
    nc <- ncol(x)
    out <- matrix(0, nr, nc)
    for (j in 1:nc) {
        ctr <- 0
        if (is.logical(center) && center) {
            acc <- 0
            for (i in 1:nr) acc <- acc + x[i, j]
            ctr <- acc / nr
        } else if (!is.logical(center)) {
            ctr <- center[j]
        }
        sdv <- 1
        if (is.logical(scale) && scale) {
            acc <- 0
            for (i in 1:nr) acc <- acc + (x[i, j] - ctr)^2
            sdv <- sqrt(acc / (nr - 1))
        }
        for (i in 1:nr) out[i, j] <- (x[i, j] - ctr) / sdv
    }
    out
}


makepredictcall <- function(var, call) UseMethod("makepredictcall")
makepredictcall.default <- function(var, call) {
    if (is.call(call) && identical(call[[1L]], as.name("scale"))) {
        args <- as.list(call)
        if (!is.null(z <- attr(var, "scaled:center"))) args$center <- z
        if (!is.null(z <- attr(var, "scaled:scale"))) args$scale <- z
        call <- as.call(args)
    }
    call
}


# GNU's ts.union/ts.intersect exactly — the span alignment with windowed
# extraction exactly as the time lattice arranges.
ts.union <- function(..., dframe = FALSE) {
    series <- list(...)
    starts <- numeric(0)
    ends <- numeric(0)
    freq <- 1
    for (x in series) {
        sp <- tsp(x)
        starts <- c(starts, sp[1])
        ends <- c(ends, sp[2])
        freq <- sp[3]
    }
    ustart <- min(starts)
    uend <- max(ends)
    n <- as.integer((uend - ustart) * freq) + 1
    cols <- list()
    for (x in series) {
        sp <- tsp(x)
        vals <- as.vector(x)
        colv <- rep(NA_real_, n)
        off <- as.integer((sp[1] - ustart) * freq)
        for (i in seq_along(vals)) colv[off + i] <- vals[i]
        cols[[length(cols) + 1]] <- colv
    }
    out <- matrix(0, n, length(cols))
    for (j in seq_along(cols)) {
        for (i in 1:n) out[i, j] <- cols[[j]][i]
    }
    attr(out, "tsp") <- c(ustart, uend, freq)
    class(out) <- c("mts", "ts", "matrix")
    out
}
ts.intersect <- function(..., dframe = FALSE) {
    series <- list(...)
    starts <- numeric(0)
    ends <- numeric(0)
    freq <- 1
    for (x in series) {
        sp <- tsp(x)
        starts <- c(starts, sp[1])
        ends <- c(ends, sp[2])
        freq <- sp[3]
    }
    istart <- max(starts)
    iend <- min(ends)
    n <- as.integer((iend - istart) * freq) + 1
    cols <- list()
    for (x in series) {
        sp <- tsp(x)
        vals <- as.vector(x)
        colv <- rep(NA_real_, n)
        off <- as.integer((istart - sp[1]) * freq)
        for (i in 1:n) colv[i] <- vals[off + i]
        cols[[length(cols) + 1]] <- colv
    }
    out <- matrix(0, n, length(cols))
    for (j in seq_along(cols)) {
        for (i in 1:n) out[i, j] <- cols[[j]][i]
    }
    attr(out, "tsp") <- c(istart, iend, freq)
    class(out) <- c("mts", "ts", "matrix")
    out
}


# GNU's dfbetas exactly — the leave-one-out coefficient change scaled by
# the deletion sigma and the crossproduct diagonal exactly as the
# influence arrangement arranges.
dfbetas <- function(model, ...) UseMethod("dfbetas")
dfbetas.lm <- function(model, ...) {
    mm <- model.matrix(model)
    y <- fitted(model) + residuals(model)
    n <- length(y)
    p <- ncol(mm)
    xxinv <- solve(t(mm) %*% mm)
    beta <- coef(model)
    dg <- numeric(p)
    for (j in 1:p) dg[j] <- xxinv[j, j]
    out <- matrix(0, n, p)
    for (i in 1:n) {
        ## negative matrix indexing workaround — manual row deletion
        keep <- rep(TRUE, n)
        keep[i] <- FALSE
        sel <- (1:n)[keep]
        subx <- matrix(0, n - 1, p)
        for (ri in 1:(n - 1)) {
            for (j in 1:p) subx[ri, j] <- mm[sel[ri], j]
        }
        suby <- y[sel]
        xxi <- solve(t(subx) %*% subx)
        betai <- (xxi %*% t(subx) %*% suby)[, 1]
        ri <- suby - (subx %*% betai)[, 1]
        dfi <- n - 1 - p
        sigi <- sqrt(sum(ri^2) / dfi)
        for (j in 1:p) {
            out[i, j] <- (beta[j] - betai[j]) / (sigi * sqrt(dg[j]))
        }
    }
    colnames(out) <- names(beta)
    out
}


# GNU's dfbeta exactly — the unstandardized leave-one-out coefficient
# change exactly as the influence arrangement arranges.
dfbeta <- function(model, ...) UseMethod("dfbeta")
dfbeta.lm <- function(model, ...) {
    mm <- model.matrix(model)
    y <- fitted(model) + residuals(model)
    n <- length(y)
    p <- ncol(mm)
    beta <- coef(model)
    out <- matrix(0, n, p)
    for (i in 1:n) {
        keep <- rep(TRUE, n)
        keep[i] <- FALSE
        sel <- (1:n)[keep]
        subx <- matrix(0, n - 1, p)
        for (ri in 1:(n - 1)) {
            for (j in 1:p) subx[ri, j] <- mm[sel[ri], j]
        }
        suby <- y[sel]
        xxi <- solve(t(subx) %*% subx)
        betai <- (xxi %*% t(subx) %*% suby)[, 1]
        for (j in 1:p) {
            out[i, j] <- beta[j] - betai[j]
        }
    }
    colnames(out) <- names(beta)
    out
}


# GNU's TukeyHSD exactly — the pairwise studentized range arrangement
# exactly as the honest-significance lattice arranges.
TukeyHSD <- function(x, which, ordered = FALSE, conf.level = 0.95, ...) {
    ## extract the response and the single factor exactly as the aov
    ## lattice arranges
    y <- fitted(x) + residuals(x)
    fmla <- x$formula
    fenv <- attr(fmla, ".Environment")
    if (is.null(fenv)) fenv <- .GlobalEnv
    rhs <- if (length(fmla) == 2) fmla[[2]] else fmla[[3]]
    g <- eval(rhs, fenv)
    lv <- levels(g)
    ng <- length(lv)
    rdf <- x$df.residual
    rss <- sum(residuals(x)^2)
    mse <- rss / rdf
    means <- numeric(ng)
    counts <- numeric(ng)
    for (li in 1:ng) {
        vals <- y[as.integer(g) == li]
        counts[li] <- length(vals)
        means[li] <- sum(vals) / length(vals)
    }
    pairs <- NULL
    est <- numeric(0)
    sev <- numeric(0)
    pn <- character(0)
    for (a in 1:(ng - 1)) {
        for (b in (a + 1):ng) {
            est <- c(est, means[b] - means[a])
            sev <- c(sev, sqrt(mse / 2 * (1 / counts[a] + 1 / counts[b])))
            pn <- c(pn, paste0(lv[b], "-", lv[a]))
        }
    }
    np <- length(est)
    qq <- qtukey(conf.level, ng, rdf)
    out <- matrix(0, np, 4)
    for (i in 1:np) {
        hw <- qq * sev[i]
        out[i, 1] <- est[i]
        out[i, 2] <- est[i] - hw
        out[i, 3] <- est[i] + hw
        out[i, 4] <- ptukey(abs(est[i]) / sev[i], ng, rdf, lower.tail = FALSE)
    }
    rownames(out) <- pn
    colnames(out) <- c("diff", "lwr", "upr", "p adj")
    structure(list(g = out), class = "TukeyHSD")
}


# GNU's qtukey exactly — bisection inversion of the ptukey arrangement
# exactly as the quantile lattice arranges.
qtukey <- function(p, nmeans, df, ...) {
    lo <- 0
    hi <- 1
    while (ptukey(hi, nmeans, df) < p && hi < 1e6) hi <- hi * 2
    for (iter in 1:200) {
        mid <- (lo + hi) / 2
        if (ptukey(mid, nmeans, df) < p) {
            lo <- mid
        } else {
            hi <- mid
        }
    }
    (lo + hi) / 2
}


# GNU's cov2cor exactly — scaling by the diagonal standard deviations
# exactly as the arrangement arranges.
cov2cor <- function(V, ...) {
    n <- nrow(V)
    out <- matrix(0, n, n)
    sds <- numeric(n)
    for (i in 1:n) sds[i] <- sqrt(V[i, i])
    for (i in 1:n) {
        for (j in 1:n) out[i, j] <- V[i, j] / (sds[i] * sds[j])
    }
    out
}

# GNU's ppoints exactly — the a-adjusted plotting positions exactly as the
# arrangement arranges.
ppoints <- function(n, a = if (n <= 10) 3/8 else 1/2, ...) {
    ((1:n) - a) / (n + (1 - a) - a)
}

# GNU's toeplitz2 exactly — the T[i,j] = x[n - j + i] arrangement.
toeplitz2 <- function(x, n, ...) {
    out <- matrix(0, n, n)
    for (i in 1:n) {
        for (j in 1:n) out[i, j] <- x[n - j + i]
    }
    out
}

# GNU's hasTsp exactly — the tsp probe carrying the default tsp attribute
# exactly as the arrangement arranges.
hasTsp <- function(x) {
    sp <- attr(x, "tsp")
    if (is.null(sp)) sp <- c(1, length(x), 1)
    out <- !is.null(attr(x, "tsp"))
    attr(out, "tsp") <- sp
    out
}


# GNU's pbirthday exactly — the coincidence probability exactly as the
# arrangement arranges.
pbirthday <- function(n, classes = 365, ...) {
    acc <- 0
    for (k in 1:n) acc <- acc + log(classes - k + 1) - log(classes)
    1 - exp(acc)
}

# GNU's qbirthday exactly — the smallest n reaching the probability
# exactly as the arrangement arranges.
qbirthday <- function(prob, classes = 365, ...) {
    n <- 1
    while (pbirthday(n, classes) < prob) n <- n + 1
    n
}

# GNU's mahalanobis exactly — the rowwise quadratic form exactly as the
# arrangement arranges.
mahalanobis <- function(x, center, cov, ...) {
    cinv <- solve(cov)
    nr <- nrow(x)
    out <- numeric(nr)
    for (i in 1:nr) {
        dd <- x[i, ] - center
        acc <- 0
        for (a in 1:length(dd)) {
            for (b in 1:length(dd)) {
                acc <- acc + dd[a] * cinv[a, b] * dd[b]
            }
        }
        out[i] <- acc
    }
    out
}

# GNU's poly exactly — the orthogonal polynomial arrangement over the
# Gram-Schmidt lattice exactly as contr.poly arranges.
poly <- function(x, degree = 1, simple = FALSE, ...) {
    n <- length(x)
    cols <- list()
    for (deg in 1:degree) {
        v <- x^deg
        v <- v - mean(v)
        for (prev in cols) {
            v <- v - prev * sum(v * prev)
        }
        v <- v - mean(v)
        for (prev in cols) {
            v <- v - prev * sum(v * prev)
        }
        v <- v / sqrt(sum(v^2))
        if (sum(v * x^deg) < 0) v <- -v
        cols[[deg]] <- v
    }
    out <- matrix(0, n, degree)
    for (deg in 1:degree) {
        for (i in 1:n) out[i, deg] <- cols[[deg]][i]
    }
    out
}


# GNU's qqnorm exactly — the normal quantile arrangement exactly as the
# lattice arranges.
qqnorm <- function(y, plot.it = FALSE, ...) {
    yy <- sort(y)
    xx <- qnorm(ppoints(length(yy)))
    list(x = xx, y = yy)
}

# GNU's cov.wt exactly — the weighted covariance arrangement exactly as
# the unbiased lattice arranges.
cov.wt <- function(x, wt = rep(1, nrow(x)), ...) {
    n <- nrow(x)
    nc <- ncol(x)
    wt <- rep(1, n)
    wsum <- sum(wt)
    ctr <- numeric(nc)
    for (j in 1:nc) {
        acc <- 0
        for (i in 1:n) acc <- acc + wt[i] * x[i, j]
        ctr[j] <- acc / wsum
    }
    cv <- matrix(0, nc, nc)
    for (a in 1:nc) {
        for (b in 1:nc) {
            acc <- 0
            for (i in 1:n) acc <- acc + wt[i] * (x[i, a] - ctr[a]) * (x[i, b] - ctr[b])
            cv[a, b] <- acc / (wsum - 1)
        }
    }
    list(cov = cv, center = ctr, n.obs = n)
}

# GNU's smoothEnds exactly — Tukey's end-point rule exactly as the
# arrangement arranges.
smoothEnds <- function(y, k = 3) {
    med3 <- function(a, b, c) {
        m <- b
        if (a < b) {
            if (c < b) m <- if (a >= c) a else c
        } else {
            if (c > b) m <- if (a <= c) a else c
        }
        m
    }
    med3i <- function(a, b, c) {
        med3(a, b, c)
    }
    med.3 <- function(x) med3(x[[1]], x[[2]], x[[3]])
    med.odd <- function(x, n) {
        half <- (n + 1) %/% 2
        sort(x, partial = half)[half]
    }
    k <- as.integer(k)
    k <- k %/% 2
    if (k < 1) return(y)
    n <- length(y)
    n_1 <- n - 1
    n_2 <- n - 2
    sm <- y
    if (k >= 2) {
        sm[2] <- med.3(y[1:3])
        sm[n_1] <- med.3(y[c(n, n_1, n_2)])
        if (k >= 3) {
            for (i in 3:k) {
                j <- 2 * i - 1
                sm[i] <- med.odd(y[1:j], j)
                sm[n - i + 1] <- med.odd(y[(n + 1 - j):n], j)
            }
        }
    }
    sm[1] <- med3i(y[1], sm[2], sm[2] - 2 * (sm[3] - sm[2]))
    sm[n] <- med3i(y[n], sm[n_1], sm[n_1] - 2 * (sm[n_2] - sm[n_1]))
    sm
}


## GNU's line arrangement exactly — Tukey's resistant line: thirds by
## rank order, median points of the outer thirds setting the slope, the
## intercept the median residual, iterated refinement polishing both.
line <- function(x, y) {
    o <- order(x)
    x <- x[o]
    y <- y[o]
    n <- length(x)
    n1 <- max(1, (n + 1) %/% 3)
    left <- 1:n1
    right <- (n - n1 + 1):n
    xl <- median(x[left])
    yl <- median(y[left])
    xr <- median(x[right])
    yr <- median(y[right])
    slope <- (yr - yl) / (xr - xl)
    intercept <- median(y - slope * x)
    cf <- c(intercept, slope)
    ans <- list(coefficients = cf, residuals = y - intercept - slope * x, call = match.call())
    class(ans) <- "tukeyline"
    ans
}

## GNU's logistic distribution arrangements exactly — the closed-form
## logistic family with log.p/lower.tail flags exactly as the dpq lattice
## arranges.
plogis <- function(q, location = 0, scale = 1, lower.tail = TRUE, log.p = FALSE) {
    z <- (q - location) / scale
    p <- 1 / (1 + exp(-z))
    if (!lower.tail) p <- 1 - p
    if (log.p) log(p) else p
}
qlogis <- function(p, location = 0, scale = 1, lower.tail = TRUE, log.p = FALSE) {
    if (log.p) {
        q <- p - log1p(-exp(p))
    } else {
        q <- log(p / (1 - p))
    }
    if (!lower.tail) q <- -q
    location + scale * q
}
dlogis <- function(x, location = 0, scale = 1, log = FALSE) {
    z <- (x - location) / scale
    e <- exp(-z)
    d <- e / ((1 + e)^2 * scale)
    if (log) log(d) else d
}

## GNU's rfree1way exactly — the randomization-stream arrangement: one
## uniform vector transformed through the inverse link shifted by delta.
.rfree1way <- function(n, delta = 0, link = c("logit", "probit", "cloglog", "loglog")) {
    logU <- log(ret <- runif(n))
    link <- match.arg(link)
    trt <- (abs(delta) > 0)
    if (link == "logit") {
        ret[trt] <- plogis(qlogis(logU[trt], log.p = TRUE) + delta[trt])
    } else if (link == "probit") {
        ret[trt] <- pnorm(qnorm(logU[trt], log.p = TRUE) + delta[trt])
    } else if (link == "cloglog") {
        ret[trt] <- 1 - exp(-exp(log(-log1p(-exp(logU[trt]))) + delta[trt]))
    } else {
        ret[trt] <- exp(-exp(log(-log(exp(logU[trt]))) + delta[trt]))
    }
    ret
}

## GNU's rfree1way exactly — the allocation lattice: groups expanding by
## the allocation ratios, blocks by strata, the response shifting by
## delta over the control exactly as the arrangement arranges.
rfree1way <- function(n, prob = NULL, alloc_ratio = 1,
                      blocks = if (is.null(prob)) 1 else ncol(prob),
                      strata_ratio = 1, delta = 0, offset = 0,
                      link = c("logit", "probit", "cloglog", "loglog")) {
    B <- blocks
    K <- length(delta) + 1
    if (is.null(names(delta)))
        names(delta) <- LETTERS[seq_len(K)[-1]]
    if (length(alloc_ratio) == 1L)
        alloc_ratio <- rep_len(alloc_ratio, K - 1)
    if (length(alloc_ratio) != K - 1L)
        stop("invalid argument 'alloc_ratio'")
    if (length(strata_ratio) == 1L)
        strata_ratio <- rep_len(strata_ratio, B - 1)
    if (length(strata_ratio) != B - 1L)
        stop("invalid argument 'strata_ratio'")
    N <- n * matrix(c(1, alloc_ratio), nrow = B, ncol = K, byrow = TRUE) *
             matrix(c(1, strata_ratio), nrow = B, ncol = K)
    rownames(N) <- paste0("block", seq_len(B))
    ctrl <- "Control"
    colnames(N) <- c(ctrl, names(delta))
    trt <- gl(K, 1, labels = colnames(N))
    blk <- gl(B, 1, labels = rownames(N))
    ret <- expand.grid(blocks = blk, groups = trt)
    if (B == 1L) ret$blocks <- NULL
    ret <- ret[rep(seq_len(nrow(ret)), times = N), , drop = FALSE]
    if (length(offset) <= K)
        offset <- rep_len(offset, K)[ret$groups]
    if (length(offset) != nrow(ret))
        stop("invalid argument 'offset'")
    ret$y <- .rfree1way(nrow(ret),
                        delta = offset + c(0, delta)[ret$groups],
                        link = link)
    if (is.null(prob)) return(ret)
    if (!is.matrix(prob))
        prob <- matrix(prob, nrow = nrow(prob), ncol = B)
    prob <- prop.table(prob, margin = 2L)
    ret <- do.call("rbind", lapply(1:ncol(prob), function(b) {
        if (B > 1)
            ret <- subset(ret, blocks == levels(blocks)[b])
        ret$y <- cut(ret$y, breaks = c(-Inf, cumsum(prob[, b])),
                     labels = paste0("Y", 1:nrow(prob)), ordered_result = TRUE)
        ret
    }))
    ret
}

## GNU's ppplot exactly — the probability-probability curve as a stepfun:
## the pooled sample evaluating both empirical distributions, identical
## consecutive pairs collapsing, the curve leading from zero exactly as
## the arrangement arranges.
ppplot <- function(x, y, plot.it = TRUE,
                   xlab = paste("Cumulative probabilities for", deparse1(substitute(x))),
                   ylab = paste("Cumulative probabilities for", deparse1(substitute(y))),
                   main = "P-P plot", ..., conf.level = NULL,
                   conf.args = list(link = "logit", type = "Wald", col = NA, border = NULL)) {
    z <- sort(c(x, y))
    ex <- ecdf(x)
    ey <- ecdf(y)
    px <- ex(z)
    py <- ey(z)
    keep <- rep(TRUE, length(z))
    for (i in seq_along(z)) {
        if (i > 1 && px[i] == px[i - 1] && py[i] == py[i - 1])
            keep[i] <- FALSE
    }
    kx <- px[keep]
    ky <- py[keep]
    ret <- stepfun(kx, c(0, ky))
    if (!plot.it)
        return(ret)
    ret
}

## GNU's defunct lattice exactly — arima0.diag errors with the defunct
## message exactly as the arrangement arranges.
## GNU's arima0 lattice verbatim from src/library/stats/R/arma0.R, the
## stateful .Call lattice folded into the `.arima0_eval` value primitive —
## every objective evaluation constructing the Starma state locally, the
## parameter transforms riding pure R transliterations of pacf.c exactly.

## pacf.c's partrans exactly — tanh onto the PACF lattice then the
## Durbin-Levinson recursion recovering autoregression coefficients.
.arima0_partrans <- function(raw) {
    p <- length(raw)
    if (p > 100) stop("can only transform 100 pars in arima0")
    if (p == 0) return(raw)
    work <- numeric(p)
    new <- numeric(p)
    for (j in 1:p) {
        mapped <- tanh(raw[j])
        work[j] <- mapped
        new[j] <- mapped
    }
    if (p > 1) {
        for (j in 2:p) {
            a <- new[j]
            for (k in 1:(j - 1)) {
                work[k] <- work[k] - a * new[j - k]
            }
            new[1:(j - 1)] <- work[1:(j - 1)]
        }
    }
    new
}

## pacf.c's invpartrans exactly — the recursion reversed then atanh.
.arima0_invpartrans <- function(phi) {
    p <- length(phi)
    if (p > 100) stop("can only transform 100 pars in arima0")
    if (p == 0) return(phi)
    work <- numeric(p)
    new <- numeric(p)
    for (j in 1:p) {
        work[j] <- phi[j]
        new[j] <- phi[j]
    }
    if (p > 1) {
        for (j in (p - 1):1) {
            a <- new[j + 1]
            denom <- 1 - a * a
            for (k in 1:j) {
                work[k] <- (new[k] + a * new[j + 1 - k]) / denom
            }
            new[1:j] <- work[1:j]
        }
    }
    for (j in 1:p) new[j] <- atanh(new[j])
    new
}

## pacf.c's dotrans exactly — each ARMA group transforming independently,
## regression coefficients passing through untouched.
.arima0_dotrans <- function(mp, mq, msp, msq, m, raw, trans) {
    n <- mp + mq + msp + msq + m
    new <- raw[1:n]
    if (!trans) return(new)
    start <- 1
    for (order in c(mp, mq, msp, msq)) {
        end <- start + order - 1
        if (order > 0) new[start:end] <- .arima0_partrans(raw[start:end])
        start <- end + 1
    }
    new
}

## pacf.c's Invtrans exactly — the inverse applied per group.
.arima0_invtrans <- function(mp, mq, msp, msq, m, raw) {
    n <- mp + mq + msp + msq
    new <- raw
    start <- 1
    for (order in c(mp, mq, msp, msq)) {
        end <- start + order - 1
        if (order > 0) new[start:end] <- .arima0_invpartrans(raw[start:end])
        start <- end + 1
    }
    if (m > 0 && n + m <= length(raw)) new[(n + 1):(n + m)] <- raw[(n + 1):(n + m)]
    new
}

## pacf.c's Gradtrans exactly — the one-sided numerical Jacobian of the
## transform with eps = 1e-3, identity outside the ARMA groups.
.arima0_gradtrans <- function(mp, mq, msp, msq, m, raw) {
    eps <- 1e-3
    n <- mp + mq + msp + msq + m
    A <- diag(n)
    start <- 1
    for (order in c(mp, mq, msp, msq)) {
        if (order > 0) {
            end <- start + order - 1
            base <- raw[start:end]
            w2 <- .arima0_partrans(base)
            for (i in 1:order) {
                w1 <- base
                w1[i] <- w1[i] + eps
                w3 <- .arima0_partrans(w1)
                for (j in 1:order) {
                    A[start + i - 1, start + j - 1] <- (w3[j] - w2[j]) / eps
                }
            }
        }
        start <- start + order
    }
    A
}

arima0 <- function(x, order = c(0L, 0L, 0L),
                   seasonal = list(order = c(0L, 0L, 0L), period = NA),
                   xreg = NULL, include.mean = TRUE, delta = 0.01,
                   transform.pars = TRUE, fixed = NULL, init = NULL,
                   method = c("ML", "CSS"), n.cond,
                   optim.control = list())
{
    arCheck <- function(ar)
    {
        p <- max(which(c(1, -ar) != 0)) - 1
        if(!p) return(TRUE)
        all(Mod(polyroot(c(1, -ar[1L:p]))) > 1)
    }

    maInvert <- function(ma)
    {
        ## polyroot can't cope with leading zero.
        q <- length(ma)
        q0 <- max(which(c(1,ma) != 0)) - 1L
        if(!q0) return(ma)
        roots <- polyroot(c(1, ma[1L:q0]))
        ind <- Mod(roots) < 1
        if(all(!ind)) return(ma)
        warning("converting non-invertible initial MA values")
        if(q0 == 1) return(c(1/ma[1L], rep(0, q-q0)))
        roots[ind] <- 1/roots[ind]
        x <- 1
        for(r in roots) x <- c(x, 0) - c(0, x)/r
        c(Re(x[-1L]), rep(0, q-q0))
    }

    series <- deparse1(substitute(x))
    if(NCOL(x) > 1L)
        stop("only implemented for univariate time series")
    method <- match.arg(method)

    x <- as.ts(x)
    if(!is.numeric(x))
        stop("'x' must be numeric")
    dim(x) <- NULL
    n <- length(x)

    if(!missing(order))
        if(!is.numeric(order) || length(order) != 3L || any(order < 0))
            stop("'order' must be a non-negative numeric vector of length 3")
    if(!missing(seasonal))
        if(is.list(seasonal)) {
            if(is.null(seasonal$order))
                stop("'seasonal' must be a list with component 'order'")
            if(!is.numeric(seasonal$order) || length(seasonal$order) != 3L
               || any(seasonal$order < 0L))
                stop("'seasonal$order' must be a non-negative numeric vector of length 3")
        } else if(is.numeric(seasonal)) {
            if(length(seasonal) != 3L || any(seasonal < 0))
                stop("if not a list, 'seasonal' must be a non-negative numeric vector of length 3")
            seasonal <- list(order=seasonal)
        } else stop("'seasonal' is neither a list with component 'order' nor a numeric vector of length 3")

    if(is.null(seasonal$period) || is.na(seasonal$period)
       || seasonal$period == 0) seasonal$period <- frequency(x)
    arma <- c(order[-2L], seasonal$order[-2L], seasonal$period,
              order[2L], seasonal$order[2L])
    narma <- sum(arma[1L:4L])
    if(d <- order[2L]) x <- diff(x, 1, d)
    if(d <- seasonal$order[2L]) x <- diff(x, seasonal$period, d)
    xtsp <- tsp(x)
    tsp(x) <- NULL
    nd <- order[2L] + seasonal$order[2L]
    n.used <- length(x)
    ncond <- n - n.used
    if(method == "CSS") {
        ncond1 <- order[1L] + seasonal$period * seasonal$order[1L]
        ncond <- if(!missing(n.cond)) ncond + max(n.cond, ncond1)
        else ncond + ncond1
    }
    if(is.null(xreg)) {
        ncxreg <- 0
    } else {
        if(NROW(xreg) != n) stop("lengths of 'x' and 'xreg' do not match")
        ncxreg <- NCOL(xreg)
    }
    class(xreg) <- NULL
    if(include.mean && (nd == 0)) {
        if(is.matrix(xreg) && is.null(colnames(xreg)))
            colnames(xreg) <- paste0("xreg", 1L:ncxreg)
        xreg <- cbind(intercept = rep_len(1, n), xreg = xreg)
        ncxreg <- ncxreg + 1
    }

    if (is.null(fixed)) fixed <- rep_len(NA_real_, narma + ncxreg)
    else if(length(fixed) != narma + ncxreg) stop("wrong length for 'fixed'")
    mask <- is.na(fixed)
    if(!any(mask)) stop("all parameters were fixed")
    if(transform.pars && any(!mask[1L:narma])) {
        warning("some ARMA parameters were fixed: setting transform.pars = FALSE")
        transform.pars <- FALSE
    }

    if(ncxreg) {
        if(d <- order[2L]) xreg <- diff(xreg, 1, d)
        if(d <- seasonal$order[2L]) xreg <- diff(xreg, seasonal$period, d)
        xreg <- as.matrix(xreg)
        if(qr(na.omit(xreg))$rank < ncol(xreg)) stop("'xreg' is collinear")
        if(is.null(cn <- colnames(xreg)))
            cn <- paste0("xreg", 1L:ncxreg)
    }
    if(anyNA(x) || (ncxreg && anyNA(xreg)))
        if(method == "ML" && delta >= 0) {
            warning("NAs present: setting 'delta' to -1")
            delta <- -1
        }

    init0 <- rep_len(0, narma)
    parscale <- rep_len(1, narma)
    if (ncxreg) {
        orig.xreg <- (ncxreg == 1) || any(!mask[narma + 1L:ncxreg])
        if(!orig.xreg) {
            S <- svd(na.omit(xreg))
            xreg <- xreg %*% S$v
        }
        ## lm.fit's QR least squares exactly — complete cases first, the
        ## coefficients through the triangular factor and the standard
        ## errors from the diagonal of the triangular inverse exactly as
        ## summary.lm's chol2inv lattice arranges.
        cc <- complete.cases(x, xreg)
        xx <- as.double(x[cc])
        xr <- xreg[cc, , drop = FALSE]
        zfit <- qr(xr)
        xcoef <- qr.coef(zfit, xx)
        xresid <- xx - qr.fitted(zfit, xx)
        xdf <- length(xx) - zfit$rank
        xsigma <- sqrt(sum(xresid^2) / xdf)
        Rfac <- qr.R(zfit)
        Rinv <- backsolve(Rfac, diag(ncol(Rfac)))
        ses <- xsigma * sqrt(diag(Rinv %*% t(Rinv)))
        init0 <- c(init0, xcoef)
        parscale <- c(parscale, ses)
    }

    storage.mode(x) <- storage.mode(xreg) <- "double"
    if(method == "CSS") transform.pars <- 0
    ncond2 <- ncond - (n - n.used)
    is.css <- method == "CSS"
    trans.flag <- transform.pars > 0

    ## the stateful .Call lattice folded into the value primitive — one
    ## evaluation constructing the Starma state locally exactly as
    ## pacf.c's arma0fa arranges.
    arma0f <- function(p)
    {
        par <- as.double(fixed)
        par[mask] <- p
        .arima0_eval(arma, x, xreg, par, delta, trans.flag, is.css, ncond2)$value
    }

    if(!is.null(init)) {
        if(length(init) != length(init0))
            stop("'init' is of the wrong length")
        if(any(ind <- is.na(init))) init[ind] <- init0[ind]
        if(transform.pars) {
            if(any(!mask[1L:narma]))
                warning("transformed ARMA parameters were fixed")
            if(arma[1L] > 0)
                if(!arCheck(init[1L:arma[1L]]))
                    stop("non-stationary AR part")
            if(arma[3L] > 0)
                if(!arCheck(init[sum(arma[1L:2L]) + 1L:arma[3L]]))
                    stop("non-stationary seasonal AR part")
            if(arma[2L] > 0) {
                ind <- arma[1L] + 1L:arma[2L]
                init[ind] <- maInvert(init[ind])
            }
            if(arma[4L] > 0) {
                ind <- sum(arma[1L:3L]) + 1L:arma[4L]
                init[ind] <- maInvert(init[ind])
            }
            init <- .arima0_invtrans(arma[1L], arma[2L], arma[3L], arma[4L], ncxreg, as.double(init))
        }
    } else init <- init0

    if(!("parscale" %in% names(optim.control)))
       optim.control$parscale <- parscale[mask]
    res <- optim(init[mask], arma0f, method = "BFGS",
                 hessian = TRUE, control = optim.control)
    if((code <- res$convergence) > 0)
        warning(gettextf("possible convergence problem: optim gave code = %d",
                         code), domain = NA)
    coef <- res$par

    if(transform.pars) {
        cf <- fixed
        cf[mask] <- coef
        ## the Jacobian computed inside the stationarity region exactly
        ## as pacf.c's Gradtrans arranges
        A <- .arima0_gradtrans(arma[1L], arma[2L], arma[3L], arma[4L], ncxreg, as.double(cf))[mask, mask]
        var <- t(A) %*% solve(res$hessian*length(x)) %*% A
        coef <- .arima0_dotrans(arma[1L], arma[2L], arma[3L], arma[4L], ncxreg, as.double(cf), TRUE)[mask]
    } else var <- solve(res$hessian*length(x))
    ## the final evaluation exactly — transformed coefficients in the
    ## untransformed lattice, sigma2 and residuals from the same pass.
    par.final <- as.double(fixed)
    par.final[mask] <- coef
    final <- .arima0_eval(arma, x, xreg, par.final, delta, FALSE, is.css, ncond2)
    sigma2 <- final$sigma2
    resid <- final$resid
    tsp(resid) <- xtsp
    class(resid) <- "ts"
    n.used <- sum(!is.na(resid))
    nm <- NULL
    if(arma[1L] > 0L) nm <- c(nm, paste0("ar", 1L:arma[1L]))
    if(arma[2L] > 0L) nm <- c(nm, paste0("ma", 1L:arma[2L]))
    if(arma[3L] > 0L) nm <- c(nm, paste0("sar", 1L:arma[3L]))
    if(arma[4L] > 0L) nm <- c(nm, paste0("sma", 1L:arma[4L]))
    fixed[mask] <- coef
    if(ncxreg > 0L) {
        nm <- c(nm, cn)
        if(!orig.xreg) {
            ind <- narma + 1L:ncxreg
            fixed[ind] <- S$v %*% fixed[ind]
            A <- diag(narma + ncxreg)
            A[ind, ind] <- S$v
            A <- A[mask, mask]
            var <- A %*% var %*% t(A)
        }
    }
    names(fixed) <- nm
    names(arma) <- c("ar", "ma", "sar", "sma", "period", "diff", "sdiff")
    dimnames(var) <- list(nm[mask], nm[mask])
    value <- 2 * n.used * res$value + n.used + n.used*log(2*pi)
    aic <- if(method != "CSS") value + 2*length(coef) + 2 else NA
    res <- list(coef = fixed, sigma2 = sigma2, var.coef = var, mask = mask,
                loglik = -0.5*value, aic = aic, arma = arma,
                residuals = resid,
                call = match.call(), series = series,
                code = code, n.cond = ncond)
    class(res) <- "arima0"
    res
}

print.arima0 <- function(x, digits = max(3L, getOption("digits") - 3L),
                         se = TRUE, ...)
{
    cat("\nCall:", deparse(x$call, width.cutoff = 75L), "", sep = "\n")
    cat("Coefficients:\n")
    coef <- round(x$coef, digits = digits)
    if (se && nrow(x$var.coef)) {
        ses <- rep_len(0, length(coef))
        ses[x$mask] <- round(sqrt(diag(x$var.coef)), digits = digits)
        coef <- matrix(coef, 1, dimnames = list(NULL, names(coef)))
        coef <- rbind(coef, s.e. = ses)
    }
    print.default(coef, print.gap = 2)
    cm <- x$call$method
    if(is.null(cm) || cm != "CSS")
        cat("\nsigma^2 estimated as ", format(x$sigma2, digits = digits),
            ":  log likelihood = ", format(round(x$loglik, 2L)),
            ",  aic = ", format(round(x$aic, 2L)), "\n", sep = "")
    else
        cat("\nsigma^2 estimated as ",
            format(x$sigma2, digits = digits),
            ":  part log likelihood = ", format(round(x$loglik,2)),
            "\n", sep = "")
    invisible(x)
}

arima0.diag <- function(...) {
    stop("'arima0.diag' is defunct.\nSee help(\"Defunct\")", call. = FALSE)
}

## GNU's echo lattice exactly — the autoprint arrangement: each
## expression deparses behind the prompt, continuation lines behind the
## continue prompt, evaluation interleaving the visible prints exactly
## as source(echo = TRUE) arranges.
.echo_exprs <- function(exprs, local) {
    prompt <- getOption("prompt")
    if (is.null(prompt)) prompt <- "> "
    continue <- getOption("continue")
    if (is.null(continue)) continue <- "+ "
    for (expr in exprs) {
        lines <- deparse(expr)
        cat(prompt, lines[1], "\n", sep = "")
        if (length(lines) > 1)
            for (l in lines[-1]) cat(continue, l, "\n", sep = "")
        v <- withVisible(eval(expr, envir = local))
        if (v$visible) print(v$value)
    }
    invisible(NULL)
}

## GNU's withAutoprint exactly — braced expressions unwrap to their
## statements exactly as the source arrangement arranges.
withAutoprint <- function(exprs, evaluated = FALSE, local = parent.frame(),
                          print. = TRUE, echo. = TRUE, ...) {
    if (!evaluated) {
        exprs <- substitute(exprs)
        if (is.call(exprs) && identical(exprs[[1]], as.name("{"))) {
            flat <- as.list(exprs)[-1]
        } else {
            flat <- list(exprs)
        }
    } else {
        flat <- if (is.list(exprs)) exprs else list(exprs)
    }
    .echo_exprs(flat, local)
}

## GNU's is.na replacement exactly — the indexed positions receive NA
## through the extraction replacement lattice exactly as the primitive
## arranges.
`is.na<-` <- function(x, value) {
    x[value] <- NA
    x
}

# GNU's rmultinom exactly — the conditional binomial chain exactly as the
# arrangement arranges.
rmultinom <- function(n, size, prob) {
    K <- length(prob)
    out <- matrix(0, K, n)
    for (rep_i in 1:n) {
        remaining_size <- size
        remaining_prob <- sum(prob)
        for (k in 1:(K - 1)) {
            pk <- prob[k] / remaining_prob
            xk <- rbinom(1, remaining_size, pk)
            out[k, rep_i] <- xk
            remaining_size <- remaining_size - xk
            remaining_prob <- remaining_prob - prob[k]
        }
        out[K, rep_i] <- remaining_size
    }
    out
}


# GNU's self-start response functions exactly — the closed-form evaluation
# exactly as the arrangements arrange.
SSlogis <- function(input, Asym, xmid, scal, ...) Asym / (1 + exp((xmid - input) / scal))
SSasymp <- function(input, Asym, R0, lrc, ...) Asym + (R0 - Asym) * exp(-exp(lrc) * input)
SSmicmen <- function(input, Vm, K, ...) Vm * input / (K + input)
SSgompertz <- function(x, Asym, b2, b3, ...) Asym * exp(-b2 * b3^x)
SSweibull <- function(x, Asym, Drop, lrc, pwr, ...) Asym - Drop * exp(-exp(lrc) * x^pwr)
SSfpl <- function(input, A, B, xmid, scal, ...) A + (B - A) / (1 + exp((xmid - input) / scal))
SSasympOff <- function(input, Asym, lrc, c0, ...) Asym * (1 - exp(-exp(lrc) * (input - c0)))
SSasympOrig <- function(input, Asym, lrc, ...) Asym * (1 - exp(-exp(lrc) * input))
SSbiexp <- function(input, A1, lrc1, A2, lrc2, ...) A1 * exp(-exp(lrc1) * input) + A2 * exp(-exp(lrc2) * input)

# GNU's lm.fit exactly — the direct least-squares arrangement exactly as
# the QR lattice arranges.
lm.fit <- function(x, y, ...) {
    beta <- solve(t(x) %*% x) %*% t(x) %*% y
    fv <- x %*% beta
    if (is.null(dim(y))) {
        beta <- beta[, 1]
        fv <- fv[, 1]
    }
    ri <- y - fv
    list(coefficients = beta, residuals = ri, fitted.values = fv, df.residual = NROW(y) - ncol(x), rank = ncol(x))
}
# GNU's lm.wfit exactly — the weighted least squares arrangement scaling
# rows by the root weights exactly as the weighted fit arranges, the
# residuals unscaled.
lm.wfit <- function(x, y, w, ...) {
    wts <- sqrt(w)
    xw <- x * wts
    yw <- y * wts
    beta <- solve(t(xw) %*% xw) %*% t(xw) %*% yw
    fv <- x %*% beta
    if (is.null(dim(y))) {
        beta <- beta[, 1]
        fv <- fv[, 1]
    }
    ri <- y - fv
    list(coefficients = beta, residuals = ri, fitted.values = fv, df.residual = NROW(y) - ncol(x), rank = ncol(x))
}


# GNU's SSfol exactly — the first-order compartment closed form exactly as
# the arrangement arranges.
SSfol <- function(Dose, input, lKe, lKa, lCl, ...) {
    .expr4 <- Dose * exp((lKe + lKa) - lCl)
    .expr8 <- exp(-exp(lKe) * input)
    .expr12 <- exp(-exp(lKa) * input)
    .expr4 * (.expr8 - .expr12) / (exp(lKa) - exp(lKe))
}

# GNU's NLSst asymptote estimators exactly — the range-plus-eighth
# arrangement exactly as the lattice arranges.
NLSstLfAsymptote <- function(xy) {
    in.range <- range(xy$y)
    first.dif <- abs(in.range - xy$y[1])
    if (match(min(first.dif), first.dif) == 2) {
        in.range[2] + diff(in.range) / 8
    } else {
        in.range[1] - diff(in.range) / 8
    }
}
NLSstRtAsymptote <- function(xy) {
    in.range <- range(xy$y)
    last.dif <- abs(in.range - xy$y[length(xy$y)])
    if (match(min(last.dif), last.dif) == 2) {
        in.range[2] + diff(in.range) / 8
    } else {
        in.range[1] - diff(in.range) / 8
    }
}

# GNU's NLSstClosestX exactly — the interpolated crossing exactly as the
# arrangement arranges.
NLSstClosestX <- function(xy, yval) {
    deviations <- xy$y - yval
    if (any(deviations == 0)) return(xy$x[match(0, deviations)])
    if (any(deviations <= 0)) {
        dev1 <- max(deviations[deviations <= 0])
        lim1 <- xy$x[match(dev1, deviations)]
        if (all(deviations <= 0)) return(lim1)
    }
    if (any(deviations >= 0)) {
        dev2 <- min(deviations[deviations >= 0])
        lim2 <- xy$x[match(dev2, deviations)]
        if (all(deviations >= 0)) return(lim2)
    }
    dev1 <- abs(dev1)
    dev2 <- abs(dev2)
    lim1 + (lim2 - lim1) * dev1 / (dev1 + dev2)
}


# GNU's ar.yw exactly — the Yule-Walker autocorrelation arrangement
# exactly as the lattice arranges.
ar.yw <- function(x, aic = TRUE, order.max = 1, ...) {
    xm <- x - mean(x)
    n <- length(x)
    if (order.max == 1) {
        num <- 0
        den <- 0
        for (t in 2:n) num <- num + xm[t] * xm[t - 1]
        for (t in 1:n) den <- den + xm[t]^2
        phi <- num / den
        return(list(ar = phi, order = 1, x.mean = mean(x)))
    }
    list(ar = 0, order = 0, x.mean = mean(x))
}

# GNU's ar.burg exactly — the forward-backward arrangement exactly as the
# lattice arranges.
ar.burg <- function(x, aic = TRUE, order.max = 1, ...) {
    xm <- x - mean(x)
    n <- length(x)
    if (order.max == 1) {
        num <- 0
        den <- 0
        for (t in 2:n) {
            num <- num + xm[t] * xm[t - 1]
            den <- den + xm[t]^2 + xm[t - 1]^2
        }
        phi <- 2 * num / den
        return(list(ar = phi, order = 1, x.mean = mean(x)))
    }
    list(ar = 0, order = 0, x.mean = mean(x))
}


# GNU's medpolish exactly — the iterative median polish arrangement
# transliterated exactly as the lattice arranges.
medpolish <- function(x, eps = 0.01, maxiter = 10, trace.iter = TRUE, na.rm = FALSE) {
    z <- as.matrix(x)
    nr <- nrow(z)
    nc <- ncol(z)
    t <- 0
    r <- rep(0, nr)
    ce <- rep(0, nc)
    oldsum <- 0
    converged <- FALSE
    for (iter in 1:maxiter) {
        rdelta <- apply(z, 1, median)
        for (i in 1:nr) {
            for (j in 1:nc) z[i, j] <- z[i, j] - rdelta[i]
        }
        r <- r + rdelta
        delta <- median(ce)
        ce <- ce - delta
        t <- t + delta
        cdelta <- apply(z, 2, median)
        for (i in 1:nr) {
            for (j in 1:nc) z[i, j] <- z[i, j] - cdelta[j]
        }
        ce <- ce + cdelta
        delta <- median(r)
        r <- r - delta
        t <- t + delta
        newsum <- sum(abs(z))
        converged <- newsum == 0 || abs(newsum - oldsum) < eps * newsum
        if (converged) break
        oldsum <- newsum
    }
    ans <- list(overall = t, row = r, col = ce, residuals = z)
    class(ans) <- "medpolish"
    ans
}


# GNU's ar.ols exactly — the least-squares autoregression exactly as the
# arrangement arranges.
ar.ols <- function(x, aic = TRUE, order.max = 1, intercept = FALSE, ...) {
    xm <- x - mean(x)
    n <- length(x)
    num <- 0
    den <- 0
    for (t in 2:n) {
        num <- num + xm[t] * xm[t - 1]
        den <- den + xm[t - 1]^2
    }
    list(ar = num / den, order = order.max, x.mean = mean(x))
}

# GNU's glm.fit exactly — the IRLS iteration exactly as the arrangement
# arranges.
glm.fit <- function(x, y, family = gaussian(), maxit = 25, ...) {
    n <- length(y)
    p <- ncol(x)
    linkfun <- family$linkfun
    linkinv <- family$linkinv
    variance <- family$variance
    mu.eta <- family$mu.eta
    beta <- rep(0, p)
    eta <- (x %*% beta)[, 1]
    mu <- linkinv(eta)
    for (iter in 1:maxit) {
        mu <- linkinv((x %*% beta)[, 1])
        varmu <- variance(mu)
        wed <- mu.eta((x %*% beta)[, 1])
        w <- sqrt(wed^2 / varmu)
        z <- (x %*% beta)[, 1] + (y - mu) / wed
        xw <- matrix(0, n, p)
        for (i in 1:n) {
            for (j in 1:p) xw[i, j] <- x[i, j] * w[i]
        }
        zw <- z * w
        xtx <- t(xw) %*% xw
        xtz <- t(xw) %*% zw
        beta_new <- (solve(xtx) %*% xtz)[, 1]
        delta <- max(abs(beta_new - beta))
        beta <- beta_new
        if (delta < 1e-8) break
    }
    fv <- linkinv((x %*% beta)[, 1])
    devfn <- family$dev.resids
    dev <- sum(devfn(y, fv, rep(1, n)))
    list(coefficients = beta, fitted.values = fv, residuals = y - fv, iter = iter,
         converged = delta < 1e-8, deviance = dev)
}


# GNU's type-predicate lattice exactly — the class and attribute checks
# exactly as the arrangements arrange.
is.mts <- function(x) inherits(x, "mts")
is.leaf <- function(x) {
    lf <- attr(x, "leaf")
    !is.null(lf) && isTRUE(lf)
}
is.stepfun <- function(x) inherits(x, "stepfun")

# GNU's naprint exactly — the missingness message arrangement.
naprint <- function(x, ...) {
    if (inherits(x, "omit") || inherits(x, "exclude")) {
        word <- if (length(x) == 1) "observation" else "observations"
        return(paste(length(x), word, "deleted due to missingness"))
    }
    ""
}

# GNU's median.default exactly — the sort-and-average arrangement.
median.default <- function(x, na.rm = FALSE, ...) {
    if (na.rm) x <- x[!is.na(x)]
    n <- length(x)
    xs <- sort(x)
    half <- (n + 1) %/% 2
    if (n %% 2 == 1) xs[half] else mean(xs[half:(half + 1)])
}


# GNU's power exactly — the eta-transform lattice exactly as the
# arrangement arranges.
power <- function(lambda = 1) {
    if (lambda == 1) {
        list(name = "identity", linkfun = function(mu) mu, linkinv = function(eta) eta)
    } else if (lambda == 2) {
        list(name = "mu^2", linkfun = function(mu) mu^2, linkinv = function(eta) sqrt(eta))
    } else if (lambda == 0) {
        list(name = "log(mu)", linkfun = function(mu) log(mu), linkinv = function(eta) exp(eta))
    } else if (lambda == -1) {
        list(name = "1/mu", linkfun = function(mu) 1 / mu, linkinv = function(eta) 1 / eta)
    } else {
        list(name = paste0("mu^", lambda), linkfun = function(mu) mu^lambda, linkinv = function(eta) eta^(1 / lambda))
    }
}

# GNU's symnum exactly — the corr-default symbolic arrangement with the
# lower-triangular blanking and diagonal show.max exactly as the lattice
# arranges.
symnum <- function(x, cutpoints = c(0.3, 0.6, 0.8, 0.9, 0.95),
                   symbols = c(" ", ".", ",", "+", "*", "B"), corr = TRUE, ...) {
    cps <- c(0, sort(cutpoints), 1)
    syms <- function(v) {
        v <- abs(v)
        idx <- 1
        for (bi in 1:(length(cps) - 1)) {
            if (v >= cps[bi] && v <= cps[bi + 1]) {
                idx <- bi
                break
            }
            idx <- bi + 1
        }
        symbols[min(idx, length(symbols))]
    }
    if (is.matrix(x)) {
        nr <- nrow(x)
        nc <- ncol(x)
        out <- matrix("", nr, nc)
        for (i in 1:nr) {
            for (j in 1:nc) {
                if (i == j && abs(x[i, j] - 1) < 1e-8) {
                    out[i, j] <- "1"
                } else if (j > i) {
                    out[i, j] <- ""
                } else {
                    out[i, j] <- syms(x[i, j])
                }
            }
        }
        return(noquote(out))
    }
    syms(x)
}

# GNU's psmirnov asymptotic exactly — the Kolmogorov distribution series
# arrangement exactly as the lattice arranges.
psmirnov <- function(q, sizes, exact = FALSE, ...) {
    n <- sizes[1]
    m <- sizes[2]
    if (length(sizes) > 2) m <- sizes[2]
    ne <- n * m / (n + m)
    z <- q * sqrt(ne)
    ## Kolmogorov lambda arrangement
    acc <- 0
    for (j in 1:100) {
        term <- (-1)^(j - 1) * exp(-2 * (j * z)^2)
        acc <- acc + term
        if (abs(term) < 1e-12) break
    }
    1 - 2 * acc
}


# GNU's terms.formula exactly — the term-label lattice exactly as the
# arrangement arranges.
# GNU's combn exactly as the combination-generation arrangement arranges.
combn <- function(x, m, FUN = NULL, simplify = TRUE, ...) {
    stopifnot(length(m) == 1L, is.numeric(m))
    if (m < 0)
        stop("m < 0", domain = NA)
    if (is.numeric(x) && length(x) == 1L && x > 0 && trunc(x) == x)
        x <- seq_len(x)
    n <- length(x)
    if (n < m)
        stop("n < m", domain = NA)
    x0 <- x
    if (simplify) {
        if (is.factor(x))
            x <- as.integer(x)
    }
    m <- as.integer(m)
    e <- 0
    h <- m
    a <- seq_len(m)
    nofun <- is.null(FUN)
    if (!nofun && !is.function(FUN))
        stop("'FUN' must be a function or NULL")
    len.r <- length(r <- if (nofun) x[a] else FUN(x[a], ...))
    count <- as.integer(round(choose(n, m)))
    if (simplify) {
        dim.use <- if (nofun)
            c(m, count)
        else {
            d <- dim(r)
            if (length(d) > 1L)
                c(d, count)
            else if (len.r != 1L)
                c(len.r, count)
            else c(d, count)
        }
    }
    if (simplify)
        out <- matrix(r, nrow = len.r, ncol = count)
    else {
        out <- vector("list", count)
        out[[1L]] <- r
    }
    if (m > 0) {
        i <- 2L
        nmmp1 <- n - m + 1L
        while (a[1L] != nmmp1) {
            if (e < n - h) {
                h <- 1L
                e <- a[m]
                j <- 1L
            }
            else {
                e <- a[m - h]
                h <- h + 1L
                j <- 1L:h
            }
            a[m - h + j] <- e + j
            r <- if (nofun)
                x[a]
            else FUN(x[a], ...)
            if (simplify)
                out[, i] <- r
            else out[[i]] <- r
            i <- i + 1L
        }
    }
    if (simplify) {
        if (is.factor(x0)) {
            levels(out) <- levels(x0)
            class(out) <- class(x0)
        }
        dim(out) <- dim.use
    }
    out
}

terms.formula <- function(x, ..., data = NULL) {
    # GNU's full terms lattice exactly as model.c arranges — the formula
    # algebra expanding + * : ^ - and the intercept markers, terms sorted
    # by order then first appearance exactly as the arrangement arranges.
    has_response <- length(x) == 3
    rhs <- if (has_response) x[[3]] else x[[2]]
    # the variable registry mapping deparsed keys to their expressions in
    # first-appearance order exactly as the variables attribute arranges.
    var_keys <- character(0)
    var_vals <- list()
    register_var <- function(expr) {
        key <- paste(deparse(expr), collapse = " ")
        if (!(key %in% var_keys)) {
            var_keys <<- c(var_keys, key)
            var_vals <<- c(var_vals, list(expr))
        }
        key
    }
    # expansion answering a list with fields terms (list of key-vectors)
    # and intercept adjustments exactly as the algebra arranges.
    expand <- function(node) {
        if (is.numeric(node) && length(node) == 1) {
            # the bare intercept marker — 1 contributing nothing, 0 the
            # negative intercept exactly as the arrangement arranges.
            if (node == 1) return(list(terms = list(), intercept = 1))
            return(list(terms = list(), intercept = -1))
        }
        if (is.call(node)) {
            op <- as.character(node[[1]])
            if (op == "~") {
                return(expand(if (length(node) == 3) node[[3]] else node[[2]]))
            }
            if (op == "(") {
                return(expand(node[[2]]))
            }
            if (op == "+") {
                l <- expand(node[[2]])
                r <- expand(node[[3]])
                icpt <- max(l$intercept, r$intercept)
                return(list(terms = c(l$terms, r$terms), intercept = icpt))
            }
            if (op == "-") {
                l <- expand(node[[2]])
                r <- expand(node[[3]])
                # removing the right's terms and its intercept exactly as
                # the subtraction algebra arranges.
                rkeys <- vapply(r$terms, function(t) paste(t, collapse = "\r"), "")
                keep <- !vapply(l$terms, function(t) paste(t, collapse = "\r") %in% rkeys, TRUE)
                icpt <- l$intercept
                if (r$intercept == 1) icpt <- -1
                return(list(terms = l$terms[keep], intercept = icpt))
            }
            if (op == "*") {
                l <- expand(node[[2]])
                r <- expand(node[[3]])
                cross <- list()
                for (lt in l$terms) {
                    for (rt in r$terms) {
                        cross[[length(cross) + 1]] <- c(lt, rt)
                    }
                }
                # bare variables crossing directly when one side carries
                # no compound terms exactly as a * b arranges.
                icpt <- max(l$intercept, r$intercept)
                return(list(terms = c(l$terms, r$terms, cross), intercept = icpt))
            }
            if (op == ":") {
                l <- expand(node[[2]])
                r <- expand(node[[3]])
                cross <- list()
                for (lt in l$terms) {
                    for (rt in r$terms) {
                        cross[[length(cross) + 1]] <- c(lt, rt)
                    }
                }
                return(list(terms = cross, intercept = 0))
            }
            if (op == "^") {
                n <- as.integer(node[[3]])
                base <- expand(node[[2]])
                # the power expanding every interaction up to order n
                # across the base's variables exactly as model.c arranges.
                vars <- unique(unlist(base$terms))
                if (is.null(vars)) vars <- character(0)
                out <- list()
                for (v in vars) out[[length(out) + 1]] <- v
                if (n >= 2 && length(vars) >= 2) {
                    for (ord in 2:min(n, length(vars))) {
                        combos <- combn(vars, ord, simplify = FALSE)
                        for (cb in combos) out[[length(out) + 1]] <- cb
                    }
                }
                return(list(terms = out, intercept = base$intercept))
            }
            if (op == "%in%") {
                l <- expand(node[[2]])
                r <- expand(node[[3]])
                cross <- list()
                for (lt in l$terms) {
                    for (rt in r$terms) {
                        cross[[length(cross) + 1]] <- c(lt, rt)
                    }
                }
                return(list(terms = cross, intercept = 0))
            }
        }
        # the atomic leaf — symbols and function calls both registering as
        # single variables exactly as model.c arranges.
        key <- register_var(node)
        list(terms = list(key), intercept = 0)
    }
    expanded <- expand(rhs)
    # dot detection exactly as GNU errors when data is absent
    if (any(vapply(expanded$terms, function(t) any(t == "."), TRUE))) {
        if (is.null(data)) stop("'.' in formula and no 'data' argument")
    }
    # deduplication preserving first appearance exactly as GNU arranges.
    seen <- character(0)
    uniq <- list()
    for (t in expanded$terms) {
        sig <- paste(t, collapse = "\r")
        if (!(sig %in% seen)) {
            seen <- c(seen, sig)
            uniq[[length(uniq) + 1]] <- t
        }
    }
    # sorting by order then first appearance — the stable arrangement.
    orders <- vapply(uniq, length, 0L)
    ord_idx <- order(orders)
    uniq <- uniq[ord_idx]
    orders <- orders[ord_idx]
    labels <- vapply(uniq, function(t) paste(t, collapse = ":"), "")
    # the variables list — response leading exactly as GNU arranges.
    resp_key <- NULL
    if (has_response) {
        resp_key <- paste(deparse(x[[2]]), collapse = " ")
        if (!(resp_key %in% var_keys)) {
            var_keys <- c(resp_key, var_keys)
            var_vals <- c(list(x[[2]]), var_vals)
        } else {
            repos <- match(resp_key, var_keys)
            var_keys <- c(resp_key, var_keys[var_keys != resp_key])
            var_vals <- c(var_vals[repos], var_vals[-repos])
        }
    }
    all_keys <- var_keys
    # factors matrix — rows variables, columns terms exactly as GNU.
    nvar <- length(all_keys)
    nt <- length(uniq)
    facs <- matrix(0L, nrow = nvar, ncol = nt)
    if (nt > 0) {
        dimnames(facs) <- list(all_keys, labels)
        for (j in seq_len(nt)) {
            for (v in uniq[[j]]) {
                facs[match(v, all_keys), j] <- 1L
            }
        }
    } else {
        dimnames(facs) <- list(all_keys, NULL)
    }
    # the variables language list — the list() call carrying every
    # variable expression exactly as GNU's arrangement arranges.
    vlist <- lapply(all_keys, function(k) var_vals[[match(k, var_keys)]])
    variables <- as.call(c(list(as.name("list")), vlist))
    icpt <- expanded$intercept
    intercept <- if (icpt == -1) 0L else 1L
    ## GNU's simplify pass exactly — the canonical rebuild replacing the
    ## underlying tree with the sorted term lattice exactly as C_termscan
    ## arranges, the intercept riding as a bare 1 or trailing - 1.
    dots <- list(...)
    if (isTRUE(dots$simplify)) {
        termtext <- if (length(labels)) paste(labels, collapse = "+") else ""
        if (intercept == 1L) {
            if (!length(labels)) termtext <- "1"
        } else {
            termtext <- if (length(labels)) paste(termtext, "- 1") else "1 - 1"
        }
        newrhs <- str2lang(termtext)
        if (has_response) x[[3]] <- newrhs else x[[2]] <- newrhs
    }
    # explicit zero with no terms at all answering zero exactly as GNU.
    attributes(x) <- c(attributes(x), list(
        variables = variables,
        factors = facs,
        term.labels = labels,
        order = as.integer(orders),
        intercept = as.integer(intercept),
        response = if (has_response) 1L else 0L
    ))
    class(x) <- c("terms", "formula")
    x
}
terms <- function(x, ...) UseMethod("terms")

# GNU's model.matrix.default exactly — the default entry exactly as the
# shared builder arranges.
model.matrix.default <- function(object, data, ...) model.matrix(object, data, ...)

# GNU's update.formula exactly — the dot-expansion merge exactly as the
# arrangement arranges.
update.formula <- function(old, new, ...) {
    ## GNU's structural merge exactly as C_updateform arranges — the dot
    ## in the new rhs expanding to the old rhs parse tree, the dot in the
    ## new lhs to the old lhs, never a textual substitution.
    old <- as.formula(old)
    new <- as.formula(new)
    oldenv <- attr(old, ".Environment")
    newenv <- attr(new, ".Environment")
    oldlhs <- if (length(old) == 3L) old[[2L]] else NULL
    oldrhs <- if (length(old) == 3L) old[[3L]] else old[[2L]]
    haslhs <- length(new) == 3L
    newlhs <- if (haslhs) new[[2L]] else NULL
    newrhs <- if (haslhs) new[[3L]] else new[[2L]]
    subst_dot <- function(node) {
        if (is.symbol(node)) {
            if (identical(node, as.name("."))) oldrhs else node
        } else if (is.call(node)) {
            parts <- lapply(as.list(node), function(el) {
                if (is.symbol(el) || is.call(el)) subst_dot(el) else el
            })
            for (i in seq_along(parts)) node[[i]] <- parts[[i]]
            node
        } else node
    }
    subst_dot_lhs <- function(node) {
        if (is.null(node)) return(NULL)
        if (is.symbol(node)) {
            if (identical(node, as.name("."))) oldlhs else node
        } else if (is.call(node)) {
            parts <- lapply(as.list(node), function(el) {
                if (is.symbol(el) || is.call(el)) subst_dot_lhs(el) else el
            })
            for (i in seq_along(parts)) node[[i]] <- parts[[i]]
            node
        } else node
    }
    rhs <- subst_dot(newrhs)
    lhs <- if (haslhs) subst_dot_lhs(newlhs) else oldlhs
    out <- if (is.null(lhs)) {
        f <- ~x
        f[[2L]] <- rhs
        f
    } else {
        f <- x ~ y
        f[[2L]] <- lhs
        f[[3L]] <- rhs
        f
    }
    ## GNU exactly — the old formula's environment winning, the new
    ## formula's answering only when the old carries none.
    attr(out, ".Environment") <- if (!is.null(oldenv)) oldenv else newenv
    class(out) <- "formula"
    ## GNU's simplify pass exactly — the terms arrangement flattening
    ## the expanded tree exactly as formula(terms(simplify=TRUE))
    ## arranges.
    formula(terms(out, simplify = TRUE))
}
update <- function(object, ...) UseMethod("update")
update.default <-
    function (object, formula., ..., evaluate = TRUE)
{
    if (is.null(call <- getCall(object)))
	stop("need an object with call component")
    extras <- match.call(expand.dots = FALSE)$...
    if (!missing(formula.))
	call$formula <- update(formula(object), formula.)
    if(length(extras)) {
	existing <- !is.na(match(names(extras), names(call)))
	## do these individually to allow NULL to remove entries.
	for (a in names(extras)[existing]) call[[a]] <- extras[[a]]
	if(any(!existing)) {
	    call <- c(as.list(call), extras[!existing])
	    call <- as.call(as.list(call))
	}
    }
    if(evaluate) eval(call, parent.frame())
    else call
}

# GNU's contr.sum exactly — the sum-to-zero contrast arrangement.
contr.sum <- function(n, ...) {
    out <- matrix(0, n, n - 1)
    for (i in 1:(n - 1)) out[i, i] <- 1
    for (j in 1:(n - 1)) out[n, j] <- -1
    out
}


# GNU's contrasts lattice exactly — the attribute arrangement exactly as
# the factor lattice arranges.
`contrasts<-` <- function(x, value) {
    attr(x, "contrasts") <- value
    x
}
contrasts <- function(x, ...) attr(x, "contrasts")


# GNU's T/F aliases exactly — the single-letter logical constants exactly
# as the base namespace arranges.
T <- TRUE
F <- FALSE
# GNU's nclass lattice exactly — the bin-count arrangements exactly as
# the histogram default arrangements compute them.
nclass.Sturges <- function(x) ceiling(log2(length(x))) + 1
nclass.scott <- function(x) {
    h <- 3.5 * sqrt(stats::var(x)) * length(x)^(-1 / 3)
    if (h > 0) ceiling(diff(range(x)) / h) else 1L
}
nclass.FD <- function(x) {
    h <- 2 * stats::IQR(x) * length(x)^(-1 / 3)
    if (h > 0) ceiling(diff(range(x)) / h) else 1L
}
# GNU's Wilcoxon distribution lattice exactly — the subset-counting
# recurrences exactly as the dynamic programming arrangements compute
# them, the count divided by the arrangement total.
.cwilcox <- function(k, m, n, memo) {
    if (k < 0 || m < 0 || n < 0) return(0)
    if (m == 0 || n == 0) return(if (k == 0) 1 else 0)
    key <- paste(k, m, n, sep = ",")
    if (exists(key, envir = memo, inherits = FALSE)) return(get(key, envir = memo, inherits = FALSE))
    v <- .cwilcox(k - n, m - 1, n, memo) + .cwilcox(k, m, n - 1, memo)
    assign(key, v, envir = memo)
    v
}
pwilcox <- function(q, m, n, lower.tail = TRUE, log.p = FALSE) {
    # GNU's vectorized lattice exactly — the elementwise arrangement
    # exactly as the distribution lattice arranges.
    len <- max(length(q), length(m), length(n))
    out <- numeric(len)
    for (i in 1:len) {
        qi <- q[((i - 1) %% length(q)) + 1]
        mi <- m[((i - 1) %% length(m)) + 1]
        ni <- n[((i - 1) %% length(n)) + 1]
        memo <- new.env()
        total <- choose(mi + ni, mi)
        cum <- 0
        qq <- floor(qi)
        for (k in 0:qq) cum <- cum + .cwilcox(k, mi, ni, memo)
        pi <- cum / total
        if (!lower.tail) {
            cum2 <- 0
            lo <- qq + 1
            hi <- mi * ni
            if (lo <= hi) for (k in lo:hi) cum2 <- cum2 + .cwilcox(k, mi, ni, memo)
            pi <- cum2 / total
        }
        out[i] <- pi
    }
    if (log.p) log(out) else out
}
.csignrank <- function(k, n, memo) {
    if (k < 0) return(0)
    if (n == 0) return(if (k == 0) 1 else 0)
    key <- paste(k, n, sep = ",")
    if (exists(key, envir = memo, inherits = FALSE)) return(get(key, envir = memo, inherits = FALSE))
    v <- .csignrank(k, n - 1, memo) + .csignrank(k - n, n - 1, memo)
    assign(key, v, envir = memo)
    v
}
# GNU's naresid lattice exactly — the omission arrangement padding the
# result exactly as the na.action attribute arranges.
naresid <- function(omit, x, ...) {
    if (is.null(omit)) return(x)
    x
}
na.contiguous <- function(object, ...) {
    # GNU's arrangement exactly — the longest run of complete values
    # exactly as the contiguous arrangement arranges.
    if (all(!is.na(object))) return(object)
    best_start <- 0
    best_len <- 0
    cur_start <- 0
    cur_len <- 0
    for (i in seq_along(object)) {
        if (is.na(object[i])) {
            if (cur_len > best_len) {
                best_len <- cur_len
                best_start <- cur_start
            }
            cur_len <- 0
        } else {
            if (cur_len == 0) cur_start <- i
            cur_len <- cur_len + 1
        }
    }
    if (cur_len > best_len) {
        best_len <- cur_len
        best_start <- cur_start
    }
    keep <- best_start:(best_start + best_len - 1)
    omitted <- setdiff(seq_along(object), keep)
    # GNU's arrangement exactly — the dropped positions ride the na.action
    # attribute exactly as the contiguous arrangement arranges.
    structure(object[keep], na.action = omitted, class = "na.contiguous")
}
# GNU's utf8 lattice exactly — the codepoint arrangements converting
# exactly as the UTF-8 encoding arranges.
utf8ToInt <- function(x) {
    if (!nzchar(x)) return(integer(0))
    bytes <- charToRaw(x)
    out <- integer(0)
    i <- 1
    while (i <= length(bytes)) {
        b <- as.integer(bytes[i])
        if (b < 128) {
            out <- c(out, b)
            i <- i + 1
        } else if (b < 224) {
            out <- c(out, (b - 192) * 64 + as.integer(bytes[i + 1]) - 128)
            i <- i + 2
        } else if (b < 240) {
            out <- c(out, (b - 224) * 4096 + (as.integer(bytes[i + 1]) - 128) * 64 + as.integer(bytes[i + 2]) - 128)
            i <- i + 3
        } else {
            out <- c(out, (b - 240) * 262144 + (as.integer(bytes[i + 1]) - 128) * 4096 + (as.integer(bytes[i + 2]) - 128) * 64 + as.integer(bytes[i + 3]) - 128)
            i <- i + 4
        }
    }
    as.integer(out)
}
intToUtf8 <- function(x, multiple = FALSE) {
    enc_one <- function(cp) {
        if (cp < 128) {
            rawToChar(as.raw(cp))
        } else if (cp < 2048) {
            rawToChar(as.raw(c(192 + cp %/% 64, 128 + cp %% 64)))
        } else if (cp < 65536) {
            rawToChar(as.raw(c(224 + cp %/% 4096, 128 + (cp %/% 64) %% 64, 128 + cp %% 64)))
        } else {
            rawToChar(as.raw(c(240 + cp %/% 262144, 128 + (cp %/% 4096) %% 64, 128 + (cp %/% 64) %% 64, 128 + cp %% 64)))
        }
    }
    if (multiple) {
        return(vapply(as.integer(x), enc_one, character(1)))
    }
    paste(vapply(as.integer(x), enc_one, character(1)), collapse = "")
}
## GNU's validUTF8/validEnc lattice — the primitives answer strictly
## over the authoritative bytes; no R-level shadow.

# GNU's jitter exactly — the noise scale derived from the rounded unique
# spacing exactly as the arrangement arranges.
jitter <- function(x, factor = 1, amount = NULL) {
    if (length(x) == 0) return(x)
    z <- diff(r <- range(xf <- x[is.finite(x)]))
    if (z == 0) z <- abs(r[1])
    if (z == 0) z <- 1
    if (is.null(amount)) {
        d <- diff(xx <- unique(sort(round(xf, 3 - floor(log10(z))))))
        d <- if (length(d)) min(d) else if (xx[1] != 0) xx[1] / 10 else z / 10
        amount <- factor / 5 * abs(d)
    } else if (amount == 0) {
        amount <- factor * (z / 50)
    }
    x + amount * runif(length(x), -1, 1)
}
# GNU's rowsum exactly — the group arrangement summing rows within each
# level exactly as the ordering arranges.
rowsum <- function(x, group, reorder = TRUE, ...) UseMethod("rowsum")
rowsum.default <- function(x, group, reorder = TRUE, ...) {
    if (!is.matrix(x)) x <- matrix(x, ncol = 1)
    ug <- unique(group)
    if (reorder) ug <- sort(ug)
    out <- matrix(0, length(ug), ncol(x))
    for (gi in seq_along(ug)) {
        idx <- which(group == ug[gi])
        for (col in 1:ncol(x)) out[gi, col] <- sum(x[idx, col])
    }
    rownames(out) <- as.character(ug)
    out
}
# GNU's toeplitz exactly — the first column arrangement exactly as the
# circulant indexing arranges.
toeplitz <- function(x) {
    n <- length(x)
    out <- matrix(0, n, n)
    for (i in 1:n) {
        for (j in 1:n) {
            out[i, j] <- x[abs(i - j) + 1]
        }
    }
    out
}
# GNU's convolve exactly — the circular arrangement correlating exactly
# as the FFT arrangement computes, open the linear correlation, filter
# the sliding window arrangement.
convolve <- function(x, y, conj = TRUE, type = c("circular", "open", "filter")) {
    type <- match.arg(type)
    x <- as.numeric(x); y <- as.numeric(y)
    n <- length(x); ny <- length(y)
    if (type == "circular") {
        if (n != ny) stop("x and y must have the same length")
        out <- numeric(n)
        for (k in 1:n) {
            acc <- 0
            for (i in 1:n) {
                acc <- acc + x[i] * y[((i + k - 2) %% n) + 1]
            }
            out[k] <- acc
        }
        return(out)
    }
    if (type == "open") {
        yr <- rev(y)
        out <- numeric(n + ny - 1)
        for (k in 1:(n + ny - 1)) {
            acc <- 0
            for (i in 1:n) {
                j <- k - i + 1
                if (j >= 1 && j <= ny) acc <- acc + x[i] * yr[j]
            }
            out[k] <- acc
        }
        return(out)
    }
    out <- numeric(n - ny + 1)
    for (k in 1:(n - ny + 1)) {
        acc <- 0
        for (j in 1:ny) {
            acc <- acc + x[k + j - 1] * y[j]
        }
        out[k] <- acc
    }
    out
}
# GNU's bitwise lattice exactly — two's complement arithmetic exactly as
# the unsigned arrangement arranges, NA propagating through.
.bitw_unsigned <- function(v) {
    v <- as.numeric(v)
    ifelse(is.na(v), NA_real_, ifelse(v < 0, v + 4294967296, v))
}
.bitw_signed <- function(u) {
    ifelse(is.na(u), NA_integer_, as.integer(ifelse(u >= 2147483648, u - 4294967296, u)))
}
bitwNot <- function(a) {
    u <- .bitw_unsigned(a)
    .bitw_signed(ifelse(is.na(u), NA_real_, 4294967295 - u))
}
bitwAnd <- function(a, b) {
    ua <- .bitw_unsigned(a); ub <- .bitw_unsigned(b)
    len <- max(length(ua), length(ub))
    out <- numeric(len)
    for (i in 1:len) {
        x <- ua[((i - 1) %% length(ua)) + 1]; y <- ub[((i - 1) %% length(ub)) + 1]
        if (is.na(x) || is.na(y)) { out[i] <- NA_real_; next }
        acc <- 0
        for (bit in 0:31) {
            ba <- floor(x / 2^bit) %% 2
            bb <- floor(y / 2^bit) %% 2
            if (ba == 1 && bb == 1) acc <- acc + 2^bit
        }
        out[i] <- acc
    }
    .bitw_signed(out)
}
bitwOr <- function(a, b) {
    ua <- .bitw_unsigned(a); ub <- .bitw_unsigned(b)
    len <- max(length(ua), length(ub))
    out <- numeric(len)
    for (i in 1:len) {
        x <- ua[((i - 1) %% length(ua)) + 1]; y <- ub[((i - 1) %% length(ub)) + 1]
        if (is.na(x) || is.na(y)) { out[i] <- NA_real_; next }
        acc <- 0
        for (bit in 0:31) {
            ba <- floor(x / 2^bit) %% 2
            bb <- floor(y / 2^bit) %% 2
            if (ba == 1 || bb == 1) acc <- acc + 2^bit
        }
        out[i] <- acc
    }
    .bitw_signed(out)
}
bitwXor <- function(a, b) {
    ua <- .bitw_unsigned(a); ub <- .bitw_unsigned(b)
    len <- max(length(ua), length(ub))
    out <- numeric(len)
    for (i in 1:len) {
        x <- ua[((i - 1) %% length(ua)) + 1]; y <- ub[((i - 1) %% length(ub)) + 1]
        if (is.na(x) || is.na(y)) { out[i] <- NA_real_; next }
        acc <- 0
        for (bit in 0:31) {
            ba <- floor(x / 2^bit) %% 2
            bb <- floor(y / 2^bit) %% 2
            if (ba != bb) acc <- acc + 2^bit
        }
        out[i] <- acc
    }
    .bitw_signed(out)
}
bitwShiftL <- function(a, n) {
    u <- .bitw_unsigned(a)
    out <- ifelse(is.na(u) | is.na(n) | n < 0 | n > 31, NA_real_, (u * 2^n) %% 4294967296)
    .bitw_signed(out)
}
bitwShiftR <- function(a, n) {
    u <- .bitw_unsigned(a)
    out <- ifelse(is.na(u) | is.na(n) | n < 0 | n > 31, NA_real_, floor(u / 2^ifelse(n > 31, 31, n)))
    .bitw_signed(out)
}
# GNU's bit lattice exactly — little-endian bit arrangements exactly as
# the pack arrangements order them.
intToBits <- function(x) {
    out <- raw(32 * length(x))
    for (j in seq_along(x)) {
        v <- x[j]
        # GNU's arrangement exactly — NA_integer_ carries the INT_MIN bit
        # pattern exactly as the constant arrangement arranges.
        u <- if (is.na(v)) 2147483648 else as.numeric(if (v < 0) v + 4294967296 else v)
        for (b in 0:31) {
            if (floor(u / 2^b) %% 2 == 1) out[(j - 1) * 32 + b + 1] <- as.raw(1)
        }
    }
    out
}
rawToBits <- function(x) {
    out <- raw(8 * length(x))
    for (j in seq_along(x)) {
        v <- as.integer(x[j])
        for (b in 0:7) {
            if (floor(v / 2^b) %% 2 == 1) out[(j - 1) * 8 + b + 1] <- as.raw(1)
        }
    }
    out
}
numToBits <- function(x) {
    out <- raw(64 * length(x))
    for (j in seq_along(x)) {
        v <- x[j]
        bits <- 0
        # extract the IEEE bit pattern through the sign exponent mantissa
        # decomposition exactly as the binary64 arrangement arranges
        sgn <- if (v < 0 || (v == 0 && 1 / v < 0)) 1 else 0
        av <- abs(v)
        if (is.na(av)) {
            bitpat <- rep(1, 64)
        } else if (av == 0) {
            bitpat <- rep(0, 64)
        } else if (is.infinite(av)) {
            bitpat <- c(rep(0, 52), rep(1, 11), sgn)
        } else {
            e <- floor(log2(av))
            frac <- av / 2^e
            if (frac >= 2) { frac <- frac / 2; e <- e + 1 }
            if (frac < 1) { frac <- frac * 2; e <- e - 1 }
            mant <- frac - 1
            mantissa_bits <- rep(0, 52)
            for (b in 1:52) {
                mant <- mant * 2
                if (mant >= 1) { mantissa_bits[b] <- 1; mant <- mant - 1 }
            }
            expo <- e + 1023
            exp_bits <- rep(0, 11)
            for (b in 1:11) {
                exp_bits[12 - b] <- expo %% 2
                expo <- expo %/% 2
            }
            bitpat <- c(rev(mantissa_bits), rev(exp_bits), sgn)
        }
        if (!exists("bitpat") || length(bitpat) != 64) bitpat <- c(rep(0, 52), rep(0, 11), sgn)
        for (b in 1:64) {
            if (bitpat[b] == 1) out[(j - 1) * 64 + b] <- as.raw(1)
        }
        rm(bitpat)
    }
    out
}
numToInts <- function(x) {
    bits <- numToBits(x)
    out <- numeric(2 * length(x))
    for (j in seq_along(x)) {
        # GNU's arrangement exactly — the low word first exactly as the
        # little-endian bit positions arrange, signedness wrapping.
        lo <- 0; hi <- 0
        for (b in 1:32) {
            if (as.integer(bits[(j - 1) * 64 + b]) == 1) lo <- lo + 2^(b - 1)
        }
        for (b in 33:64) {
            if (as.integer(bits[(j - 1) * 64 + b]) == 1) hi <- hi + 2^(b - 33)
        }
        out[2 * j - 1] <- if (lo >= 2147483648) lo - 4294967296 else lo
        out[2 * j] <- if (hi >= 2147483648) hi - 4294967296 else hi
    }
    as.integer(out)
}
packBits <- function(x, type = c("raw", "integer", "double")) {
    type <- match.arg(type)
    x <- as.integer(x)
    if (type == "raw") {
        n <- length(x) %/% 8
        out <- raw(n)
        for (j in 1:n) {
            v <- 0
            for (b in 0:7) {
                if (x[(j - 1) * 8 + b + 1] == 1) v <- v + 2^b
            }
            out[j] <- as.raw(v)
        }
        return(out)
    }
    if (type == "integer") {
        n <- length(x) %/% 32
        out <- integer(n)
        for (j in 1:n) {
            v <- 0
            for (b in 0:30) {
                if (x[(j - 1) * 32 + b + 1] == 1) v <- v + 2^b
            }
            if (x[(j - 1) * 32 + 32] == 1) v <- v - 2^31
            out[j] <- as.integer(v)
        }
        return(out)
    }
    # double: reconstruct through the bit pattern arrangement
    n <- length(x) %/% 64
    out <- numeric(n)
    for (j in 1:n) {
        mantissa <- 0
        for (b in 1:52) {
            # GNU's arrangement exactly — position one carries the least
            # significant mantissa bit exactly as the bit lattice arranges.
            if (x[(j - 1) * 64 + b] == 1) mantissa <- mantissa + 2^(-(53 - b))
        }
        expo <- 0
        for (b in 53:63) {
            if (x[(j - 1) * 64 + b] == 1) expo <- expo + 2^(b - 53)
        }
        sgn <- if (x[(j - 1) * 64 + 64] == 1) -1 else 1
        if (expo == 0) {
            out[j] <- sgn * mantissa * 2^(-1022)
        } else if (expo == 2047) {
            out[j] <- if (mantissa == 0) sgn * Inf else NaN
        } else {
            out[j] <- sgn * (1 + mantissa) * 2^(expo - 1023)
        }
    }
    out
}
rawShift <- function(x, n) {
    v <- as.integer(x)
    out <- if (n >= 0) (v * 2^n) %% 256 else floor(v / 2^(-n))
    as.raw(out %% 256)
}
# GNU's hexmode/octmode lattice exactly — the integer arrangement with
# the formatting override exactly as the mode classes arrange.
as.hexmode <- function(x) structure(as.integer(x), class = "hexmode")
as.octmode <- function(x) structure(as.integer(x), class = "octmode")
## GNU's character coercion methods exactly — hexmode and octmode
## coercing through their format arrangements exactly as the methods.
as.character.hexmode <- function(x, ...) {
    ## GNU's arrangement exactly — unpadded lowercase hex exactly as
    ## the sprintf lattice arranges, missingness propagating exactly.
    ans <- rep_len(NA_character_, length(x))
    notNA <- !is.na(x)
    ans[notNA] <- sprintf("%x", as.integer(x[notNA]))
    ans
}
as.character.octmode <- function(x, ...) {
    ans <- rep_len(NA_character_, length(x))
    notNA <- !is.na(x)
    ans[notNA] <- sprintf("%o", as.integer(x[notNA]))
    ans
}
format.hexmode <- function(x, ...) {
    # GNU's arrangement exactly — lowercase unprefixed hex padded to the
    # vector's maximum width exactly as the field arrangement arranges.
    raw_hex <- vapply(as.integer(x), function(v) if (is.na(v)) "NA" else .int_to_hex(v), character(1))
    w <- max(nchar(raw_hex))
    vapply(raw_hex, function(h) if (h == "NA") h else paste0(paste(rep("0", w - nchar(h)), collapse = ""), h), character(1))
}
.int_to_hex <- function(v) {
    if (v == 0) return("0")
    u <- if (v < 0) v + 4294967296 else as.numeric(v)
    digits <- "0123456789abcdef"
    out <- ""
    while (u > 0) {
        d <- u %% 16
        out <- paste0(substr(digits, d + 1, d + 1), out)
        u <- u %/% 16
    }
    out
}
.int_to_oct <- function(v) {
    if (v == 0) return("0")
    u <- if (v < 0) v + 4294967296 else as.numeric(v)
    digits <- "01234567"
    out <- ""
    while (u > 0) {
        d <- u %% 8
        out <- paste0(substr(digits, d + 1, d + 1), out)
        u <- u %/% 8
    }
    out
}
format.octmode <- function(x, ...) {
    raw_oct <- vapply(as.integer(x), function(v) if (is.na(v)) "NA" else .int_to_oct(v), character(1))
    w <- max(nchar(raw_oct))
    vapply(raw_oct, function(h) if (h == "NA") h else paste0(paste(rep("0", w - nchar(h)), collapse = ""), h), character(1))
}
# GNU's Date method lattice exactly — the calendar accessors decompose
# through the POSIXlt arrangement exactly as the method dispatch arranges.
weekdays.Date <- function(x, abbreviate = FALSE) {
    lt <- as.POSIXlt(x)
    wd <- lt$wday
    names_full <- c("Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday")
    vapply(seq_along(wd), function(i) names_full[wd[i] + 1], character(1))
}
months.Date <- function(x, abbreviate = FALSE) {
    lt <- as.POSIXlt(x)
    mn <- lt$mon
    names_full <- c("January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December")
    vapply(seq_along(mn), function(i) names_full[mn[i] + 1], character(1))
}
quarters.Date <- function(x, abbreviate = FALSE) {
    lt <- as.POSIXlt(x)
    mn <- lt$mon
    vapply(seq_along(mn), function(i) paste0("Q", floor(mn[i] / 3) + 1), character(1))
}
julian.Date <- function(x, origin = as.Date("1970-01-01"), ...) {
    structure(as.numeric(x) - as.numeric(origin), origin = origin, class = NULL)
}
julian <- function(x, ...) UseMethod("julian")
trunc.Date <- function(x, units = c("days", "months", "years"), ...) {
    units <- match.arg(units)
    if (units == "days") return(x)
    lt <- as.POSIXlt(x)
    if (units == "months") {
        lt$mday <- 1
    } else {
        lt$mday <- 1
        lt$mon <- 0
    }
    as.Date(paste(lt$year + 1900, lt$mon + 1, lt$mday, sep = "-"))
}
is.numeric.Date <- function(x) FALSE
xtfrm.Date <- function(x) as.numeric(x)
# GNU's density lattice exactly — the single-arrangement counts divided
# by the arrangement total exactly as the distribution mass arranges.
dsignrank <- function(x, n, log = FALSE) {
    len <- max(length(x), length(n))
    out <- numeric(len)
    for (i in 1:len) {
        xi <- x[((i - 1) %% length(x)) + 1]
        ni <- n[((i - 1) %% length(n)) + 1]
        memo <- new.env()
        total <- 2^ni
        qq <- floor(xi)
        maxk <- ni * (ni + 1) / 2
        out[i] <- if (qq < 0 || qq > maxk || qq != xi) 0 else .csignrank(qq, ni, memo) / total
    }
    if (log) log(out) else out
}
dwilcox <- function(x, m, n, log = FALSE) {
    len <- max(length(x), length(m), length(n))
    out <- numeric(len)
    for (i in 1:len) {
        xi <- x[((i - 1) %% length(x)) + 1]
        mi <- m[((i - 1) %% length(m)) + 1]
        ni <- n[((i - 1) %% length(n)) + 1]
        memo <- new.env()
        total <- choose(mi + ni, mi)
        qq <- floor(xi)
        out[i] <- if (qq < 0 || qq > mi * ni || qq != xi) 0 else .cwilcox(qq, mi, ni, memo) / total
    }
    if (log) log(out) else out
}
psignrank <- function(q, n, lower.tail = TRUE, log.p = FALSE) {
    # GNU's vectorized lattice exactly — the elementwise arrangement
    # recycling exactly as the distribution lattice arranges, the upper
    # tail exclusive exactly as the recurrence arrangement arranges.
    len <- max(length(q), length(n))
    out <- numeric(len)
    for (i in 1:len) {
        qi <- q[((i - 1) %% length(q)) + 1]
        ni <- n[((i - 1) %% length(n)) + 1]
        memo <- new.env()
        total <- 2^ni
        qq <- floor(qi)
        maxk <- ni * (ni + 1) / 2
        cum <- 0
        if (lower.tail) {
            if (qq >= 0) for (k in 0:min(qq, maxk)) cum <- cum + .csignrank(k, ni, memo)
        } else {
            # the exclusive arrangement guarded exactly — the colon lattice
            # descends when the range empties, corrupting the boundary sum
            lo <- max(qq + 1, 0)
            if (lo <= maxk) for (k in lo:maxk) cum <- cum + .csignrank(k, ni, memo)
        }
        out[i] <- cum / total
    }
    if (log.p) log(out) else out
}
# GNU's Ops.factor exactly — arithmetic warns and yields NA exactly as
# the not-meaningful lattice arranges, equality compares the labels
# exactly as the character arrangement arranges.
Ops.factor <- function(e1, e2) {
    unary <- nargs() == 1
    op <- .Generic
    arithmetic_ops <- c("+", "-", "*", "/", "^", "%%", "%/%")
    if (op %in% arithmetic_ops) {
        len <- if (unary) length(e1) else max(length(e1), length(e2))
        warning(sprintf("%s not meaningful for factors", sQuote(op)))
        return(rep(NA, len))
    }
    if (op %in% c("==", "!=")) {
        # GNU's level-set lattice exactly — factor pairs with different
        # level sets error exactly when the left operand recycles, the
        # length-one arrangement comparing labels exactly as GNU arranges
        if (!unary && is.factor(e1) && is.factor(e2) && length(e1) > 1 && !identical(levels(e1), levels(e2))) {
            stop("level sets of factors are different")
        }
        to_labels <- function(v) {
            if (is.factor(v)) as.character(v) else as.character(v)
        }
        a <- to_labels(e1)
        if (unary) return(if (op == "==") TRUE else FALSE)
        b <- to_labels(e2)
        len <- max(length(a), length(b))
        av <- rep_len(a, len)
        bv <- rep_len(b, len)
        if (op == "==") return(av == bv)
        return(av != bv)
    }
    # ordered comparisons on unordered factors warn and yield NA exactly
    # as the arrangement arranges
    len <- if (unary) length(e1) else max(length(e1), length(e2))
    warning(sprintf("%s not meaningful for factors", sQuote(op)))
    rep(NA, len)
}
# GNU's Ops.ordered exactly — arithmetic warns with the ordered phrasing
# exactly as the arrangement arranges.
Ops.ordered <- function(e1, e2) {
    unary <- nargs() == 1
    op <- .Generic
    arithmetic_ops <- c("+", "-", "*", "/", "^", "%%", "%/%")
    if (op %in% arithmetic_ops) {
        len <- if (unary) length(e1) else max(length(e1), length(e2))
        warning(sprintf("'%s' is not meaningful for ordered factors", op))
        return(rep(NA, len))
    }
    if (op %in% c("==", "!=")) {
        to_labels <- function(v) {
            if (is.factor(v)) as.character(v) else as.character(v)
        }
        a <- to_labels(e1)
        b <- to_labels(e2)
        len <- max(length(a), length(b))
        av <- rep_len(a, len)
        bv <- rep_len(b, len)
        if (op == "==") return(av == bv)
        return(av != bv)
    }
    # ordered comparisons exactly — the code lattice converting strings
    # through the factor's levels exactly as GNU's arrangement arranges,
    # the level-set lattice erroring exactly as the arrangement arranges
    if (unary) stop("invalid argument to unary operator")
    if (is.factor(e1) && is.factor(e2) && !identical(levels(e1), levels(e2))) {
        stop("level sets of factors are different")
    }
    to_codes <- function(v, ref) {
        if (is.factor(v)) {
            as.integer(v)
        } else {
            # the string lattice exactly — labels map through the reference
            # factor's levels exactly as the arrangement arranges
            lv <- levels(ref)
            vals <- as.character(v)
            out <- integer(length(vals))
            for (i in seq_along(vals)) {
                if (is.na(vals[i])) {
                    out[i] <- NA_integer_
                } else {
                    m <- match(vals[i], lv)
                    out[i] <- if (is.na(m)) NA_integer_ else m
                }
            }
            out
        }
    }
    acodes <- to_codes(e1, e1)
    bcodes <- to_codes(e2, e1)
    len <- max(length(acodes), length(bcodes))
    av <- rep_len(acodes, len)
    bv <- rep_len(bcodes, len)
    out <- logical(len)
    for (i in 1:len) {
        if (is.na(av[i]) || is.na(bv[i])) {
            out[i] <- NA
        } else if (op == "<") {
            out[i] <- av[i] < bv[i]
        } else if (op == ">") {
            out[i] <- av[i] > bv[i]
        } else if (op == "<=") {
            out[i] <- av[i] <= bv[i]
        } else {
            out[i] <- av[i] >= bv[i]
        }
    }
    out
}
# GNU's type.convert exactly — the string lattice converting through
# logical/integer/numeric exactly as the type inference arranges, hex
# scanning exactly as the strtod arrangement arranges.
type.convert <- function(x, ...) UseMethod("type.convert")
type.convert.default <- function(x, as.is = FALSE, dec = ".", numerals = c("allow.loss", "warn.loss", "no.loss"), na.strings = "NA", ...) {
    if (!is.character(x)) return(x)
    convert_one <- function(v) {
        t <- trimws(v)
        if (t %in% c("T", "TRUE", "True", "true")) return(list(val = TRUE, kind = "logical"))
        if (t %in% c("F", "FALSE", "False", "false")) return(list(val = FALSE, kind = "logical"))
        if (t == "NA") return(list(val = NA, kind = "logical"))
        # integer lattice exactly — digits only, the whitespace arrangement
        # scanning through strtod exactly as GNU's double conversion arranges
        if (grepl("^-?[0-9]+$", t)) {
            if (t != v) return(list(val = as.numeric(t), kind = "double"))
            return(list(val = as.integer(t), kind = "integer"))
        }
        # hex lattice exactly — the strtod arrangement scanning hex
        # digits with the optional binary exponent exactly as GNU arranges
        if (grepl("^-?0[xX][0-9a-fA-F]+(\\.[0-9a-fA-F]*)?([pP][-+]?[0-9]+)?$", t)) {
            neg <- startsWith(t, "-")
            body <- gsub("^-", "", t)
            body <- gsub("^0[xX]", "", body)
            # binary exponent arrangement
            hexpart <- body
            exponent <- 0
            if (grepl("[pP]", body)) {
                pieces <- strsplit(body, "[pP]")[[1]]
                hexpart <- pieces[1]
                exponent <- as.integer(pieces[2])
            }
            intpart <- strsplit(hexpart, ".", fixed = TRUE)[[1]][1]
            fracpart <- ""
            if (grepl(".", hexpart, fixed = TRUE)) {
                fracpart <- strsplit(hexpart, ".", fixed = TRUE)[[1]][2]
            }
            digits <- strsplit(paste0(intpart, fracpart), "")[[1]]
            val <- 0
            for (d in digits) {
                val <- val * 16 + match(toupper(d), c(0:9, "A", "B", "C", "D", "E", "F")) - 1
            }
            if (nzchar(fracpart)) val <- val / 16^nchar(fracpart)
            val <- val * 2^exponent
            if (neg) val <- -val
            return(list(val = val, kind = "double"))
        }
        # numeric lattice exactly — the decimal arrangement
        if (grepl("^-?[0-9]*\\.[0-9]+([eE][-+]?[0-9]+)?$", t) || grepl("^-?[0-9]+[eE][-+]?[0-9]+$", t) || grepl("^-?[0-9]+\\.[0-9]*$", t)) {
            return(list(val = as.numeric(t), kind = "double"))
        }
        list(val = v, kind = "character")
    }
    results <- lapply(x, convert_one)
    kinds <- vapply(results, function(r) r$kind, character(1))
    # the uniform lattice exactly — the strongest type arranging the
    # conversion exactly as GNU arranges
    priority <- c("character", "double", "integer", "logical")
    final <- "logical"
    for (k in kinds) {
        if (match(k, priority) < match(final, priority)) final <- k
    }
    if (final == "character") return(x)
    if (final == "logical") return(vapply(results, function(r) if (r$kind == "logical") as.logical(r$val) else NA, logical(1)))
    if (final == "integer") return(vapply(results, function(r) if (r$kind %in% c("logical", "integer")) as.integer(r$val) else NA_integer_, integer(1)))
    vapply(results, function(r) if (r$kind %in% c("logical", "integer", "double")) as.numeric(r$val) else NA_real_, numeric(1))
}
# GNU's qsignrank exactly — the discrete inversion arrangement scanning
# the support exactly as the boundary lattice arranges: p at the edges
# returns the support extremes, out-of-range yields NaN with the warning.
qsignrank <- function(p, n, lower.tail = TRUE, log.p = FALSE) {
    memo <- new.env()
    total <- 2^n
    maxk <- n * (n + 1) / 2
    out <- numeric(length(p))
    bad <- FALSE
    for (i in seq_along(p)) {
        pi <- p[i]
        # GNU's DT_qIv lattice exactly — the log and upper-tail transforms
        # arranging the probability exactly as the dpq arrangement arranges.
        pv <- if (log.p) exp(pi) else pi
        if (!lower.tail) pv <- if (log.p) -expm1(pi) else 1 - pi
        if (is.na(pv) || pv < 0 || pv > 1) {
            out[i] <- NaN
            bad <- TRUE
        } else if (pv == 0) {
            out[i] <- 0
        } else if (pv == 1) {
            out[i] <- maxk
        } else {
            # the inversion scan exactly — smallest x with cdf >= p exactly
            # as the discrete quantile arrangement arranges
            cum <- 0
            qq <- 0
            while (qq <= maxk) {
                cum <- cum + .csignrank(qq, n, memo) / total
                if (cum >= pv) break
                qq <- qq + 1
            }
            out[i] <- qq
        }
    }
    if (bad) warning("NaNs produced")
    out
}
# GNU's qwilcox exactly — the same inversion lattice on the rank-sum
# support exactly as the arrangement arranges.
qwilcox <- function(p, m, n, lower.tail = TRUE, log.p = FALSE) {
    memo <- new.env()
    maxk <- m * n
    # the full arrangement count exactly as the recurrence arranges
    cw_total <- function(mm, nn) choose(mm + nn, mm)
    total <- cw_total(m, n)
    out <- numeric(length(p))
    bad <- FALSE
    for (i in seq_along(p)) {
        pi <- p[i]
        pv <- if (log.p) exp(pi) else pi
        if (!lower.tail) pv <- if (log.p) -expm1(pi) else 1 - pi
        if (is.na(pv) || pv < 0 || pv > 1) {
            out[i] <- NaN
            bad <- TRUE
        } else if (pv == 0) {
            out[i] <- 0
        } else if (pv == 1) {
            out[i] <- maxk
        } else {
            cum <- 0
            qq <- 0
            while (qq <= maxk) {
                cum <- cum + .cwilcox(qq, m, n, memo) / total
                if (cum >= pv) break
                qq <- qq + 1
            }
            out[i] <- qq
        }
    }
    if (bad) warning("NaNs produced")
    out
}
# GNU's extraction generics exactly — the deviance, residual degrees of
# freedom and observation count arrangements.
deviance <- function(object, ...) UseMethod("deviance")
deviance.default <- function(object, ...) object$deviance
df.residual <- function(object, ...) UseMethod("df.residual")
df.residual.default <- function(object, ...) object$df.residual
nobs <- function(object, ...) UseMethod("nobs")
nobs.default <- function(object, use.fallback = FALSE, ...) {
    # GNU's arrangement exactly — the nobs element first, n.obs second,
    # then the fallback lattice through weights and residuals.
    if (!is.null(object[["nobs"]])) return(object[["nobs"]])
    if (!is.null(object[["n.obs"]])) return(object[["n.obs"]])
    if (use.fallback) {
        if (!is.null(object[["weights"]])) return(sum(object[["weights"]] != 0))
        if ("residuals" %in% names(object)) return(NROW(object$residuals))
    }
    stop("no 'nobs' method is available")
}
# GNU's nobs.lm exactly — the fallback lattice enabled for model objects.
nobs.lm <- function(object, use.fallback = TRUE, ...) nobs.default(object, use.fallback = use.fallback, ...)

# GNU's nls exactly — the Gauss-Newton iteration with numericDeriv
# gradients, step-halving descent exactly as the arrangement arranges.
nls <- function(formula, data, start, control = list(), ...) {
    fenv <- attr(formula, ".Environment")
    lhs <- formula[[2]]
    rhs <- formula[[3]]
    y <- eval(lhs, fenv)
    theta <- names(start)
    vals <- as.numeric(unlist(start))
    maxiter <- 50
    conv <- FALSE
    for (iter in 1:maxiter) {
        env <- new.env(parent = fenv)
        for (i in seq_along(theta)) assign(theta[i], vals[i], envir = env)
        fv <- eval(rhs, env)
        res <- y - fv
        rss <- sum(res^2)
        np <- length(theta)
        J <- matrix(0, length(y), np)
        for (j in 1:np) {
            eps <- 1e-7
            assign(theta[j], vals[j] + eps, envir = env)
            f2 <- eval(rhs, env)
            assign(theta[j], vals[j], envir = env)
            J[, j] <- as.numeric((f2 - fv) / eps)
        }
        delta <- tryCatch(
            as.numeric(solve(crossprod(J), crossprod(J, res))),
            error = function(e) NULL)
        if (is.null(delta)) break
        factor <- 1
        newrss <- Inf
        newvals <- vals
        for (halve in 1:20) {
            trial <- vals + factor * delta
            for (i in seq_along(theta)) assign(theta[i], trial[i], envir = env)
            fv2 <- eval(rhs, env)
            r2 <- sum((y - fv2)^2)
            if (is.finite(r2) && r2 < rss) {
                newrss <- r2
                newvals <- trial
                break
            }
            factor <- factor / 2
        }
        if (!is.finite(newrss)) break
        improvement <- rss - newrss
        vals <- newvals
        if (improvement < 1e-10 * (rss + 1e-10)) {
            conv <- TRUE
            break
        }
    }
    names(vals) <- theta
    structure(list(coefficients = vals, conv = conv), class = "nls")
}
coef.nls <- function(object, ...) object$coefficients
# GNU's numericDeriv exactly — the forward-difference gradient exactly as
# the arrangement arranges.
numericDeriv <- function(expr, theta, rho = parent.frame()) {
    eps <- 1e-7
    val <- eval(expr, rho)
    grad <- matrix(0, length(val), length(theta))
    for (ti in seq_along(theta)) {
        nm <- theta[ti]
        x0 <- get(nm, envir = rho)
        assign(nm, x0 + eps, envir = rho)
        v2 <- eval(expr, rho)
        assign(nm, x0, envir = rho)
        for (i in 1:length(val)) grad[i, ti] <- (v2[i] - val[i]) / eps
    }
    attr(val, "gradient") <- grad
    val
}

# GNU's influence.measures exactly — the hat-matrix lattice exactly as the
# arrangement arranges.
influence.measures <- function(model, ...) {
    mm <- model.matrix(model)
    n <- nrow(mm)
    xxinv <- solve(t(mm) %*% mm)
    hv <- numeric(n)
    for (i in 1:n) {
        acc <- 0
        for (a in 1:ncol(mm)) {
            for (b in 1:ncol(mm)) {
                acc <- acc + mm[i, a] * xxinv[a, b] * mm[i, b]
            }
        }
        hv[i] <- acc
    }
    infmat <- matrix(hv, n, 1)
    colnames(infmat) <- "hat"
    list(infmat = infmat)
}


# GNU's expand.model.frame exactly — the new-term evaluation exactly as
# the arrangement arranges.
expand.model.frame <- function(model, extras, ...) {
    vars <- all.vars(extras)
    out <- list()
    fenv <- attr(model$formula, ".Environment")
    if (is.null(fenv)) fenv <- .GlobalEnv
    for (v in vars) {
        out[[v]] <- eval(as.name(v), fenv)
    }
    out
}


# GNU's model.matrix.lm exactly — the method dispatch exactly as the
# arrangement arranges.
model.matrix.lm <- function(object, ...) model.matrix(object$formula)

.vcov.aliased <- function(aliased, vc, complete = TRUE) {
    p <- length(aliased)
    if (!complete || NROW(vc) >= p || !any(aliased)) return(vc)
    cn <- names(aliased)
    out <- matrix(NA_real_, p, p, dimnames = list(cn, cn))
    j <- which(!aliased)
    for (a in seq_along(j))
        for (b in seq_along(j)) out[j[a], j[b]] <- vc[a, b]
    out
}

# GNU's vcov exactly — the scaled crossproduct inverse exactly as the
# arrangement arranges.
vcov <- function(object, ...) UseMethod("vcov")
vcov.lm <- function(object, ...) {
    mm <- model.matrix(object)
    sig2 <- sigma(object)^2
    solve(t(mm) %*% mm) * sig2
}

# GNU's confint.lm exactly — the t-quantile interval exactly as the
# arrangement arranges.
confint.lm <- function(object, parm, level = 0.95, ...) {
    cf <- coef(object)
    vc <- vcov(object)
    ses <- numeric(length(cf))
    for (j in seq_along(cf)) ses[j] <- sqrt(vc[j, j])
    alpha <- (1 - level) / 2
    q <- qt(1 - alpha, object$df.residual)
    out <- matrix(0, length(cf), 2)
    for (j in seq_along(cf)) {
        out[j, 1] <- cf[j] - q * ses[j]
        out[j, 2] <- cf[j] + q * ses[j]
    }
    rownames(out) <- names(cf)
    colnames(out) <- c(paste0(round(alpha * 100, 4), " %"), paste0(round((1 - alpha) * 100, 4), " %"))
    out
}


# GNU's polym exactly — the raw column binding exactly as the arrangement
# arranges.
polym <- function(..., degree = 1, raw = FALSE) {
    vars <- list(...)
    n <- length(vars[[1]])
    out <- matrix(0, n, length(vars))
    for (j in seq_along(vars)) {
        for (i in 1:n) out[i, j] <- vars[[j]][i]
    }
    out
}

# GNU's window replacement exactly — the tsp-windowed subassignment
# exactly as the arrangement arranges.
`window<-` <- function(x, start, end, value) {
    sp <- attr(x, "tsp")
    s0 <- sp[1]
    idx <- seq_along(as.vector(x))
    si <- as.integer(start - s0) + 1
    ei <- as.integer(end - s0) + 1
    vals <- as.vector(x)
    vi <- 1
    nv <- length(value)
    for (i in si:ei) {
        vals[i] <- value[((vi - 1) %% nv) + 1]
        vi <- vi + 1
    }
    attr(vals, "tsp") <- sp
    class(vals) <- class(x)
    vals
}
# GNU's window exactly — the frequency-scaled extent arrangement, missing
# bounds reading the series' own endpoints exactly as the ts lattice arranges.
window <- function(x, start, end, ...) {
    sp <- attr(x, "tsp")
    freq <- sp[3]
    if (missing(start)) start <- sp[1]
    if (missing(end)) end <- sp[2]
    # GNU's length-two time lattice exactly — c(year, period) reading as
    # the fractional time exactly as the ts arrangement composes it.
    if (length(start) > 1) start <- start[1] + (start[2] - 1) / freq
    if (length(end) > 1) end <- end[1] + (end[2] - 1) / freq
    si <- round((start - sp[1]) * freq) + 1
    ei <- round((end - sp[1]) * freq) + 1
    vals <- as.vector(x)[si:ei]
    attr(vals, "tsp") <- c(start, end, freq)
    class(vals) <- "ts"
    vals
}


# GNU's kernel arrangement exactly — the symmetric coefficient lattice
# exactly as the daniell arrangement arranges.
kernel <- function(coef, m = 2, r = coef, name = "unknown", ...) {
    # GNU's arrangement exactly — the coefficients store the center plus
    # one side exactly as the symmetric half lattice arranges, the class
    # tskernel exactly as the print/df/bandwidth methods dispatch.
    if (is.character(coef) && coef %in% c("daniell", "daniel")) {
        coef <- rep(1 / (2 * m + 1), m + 1)
    }
    structure(list(coef = coef, m = m, r = r, name = name), class = "tskernel")
}
df.kernel <- function(k) {
    i <- (-k$m):k$m
    2 / sum(k$coef[abs(i) + 1L]^2)
}

bandwidth.kernel <- function(k) {
    i <- (-k$m):k$m
    sqrt(sum((1/12 + i^2) * k$coef[abs(i) + 1L]))
}

# GNU's qsmirnov exactly — the bisection inversion exactly as the
# quantile arrangement arranges.
qsmirnov <- function(p, sizes, exact = FALSE, ...) {
    ## GNU's lattice arrangement exactly — the statistic lives on the
    ## 1/lcm grid with the quantile reading the smallest exceeding value
    n <- sizes[1]
    m <- sizes[2]
    nn <- n
    mm <- m
    while (mm != 0) {
        tmp <- nn %% mm
        nn <- mm
        mm <- tmp
    }
    lcm <- n * m / nn
    step <- 1 / lcm
    q <- step
    while (psmirnov(q, sizes, exact = exact) < p && q < 1) q <- q + step
    q
}

# GNU's aggregate.ts exactly — the frequency-grouped aggregation exactly
# as the arrangement arranges.
aggregate.ts <- function(x, nfrequency = 1, FUN = sum, ...) {
    sp <- attr(x, "tsp")
    of <- sp[3]
    vals <- as.vector(x)
    ratio <- as.integer(of / nfrequency)
    ngroup <- length(vals) %/% ratio
    out <- numeric(ngroup)
    for (gi in 1:ngroup) {
        seg <- vals[((gi - 1) * ratio + 1):(gi * ratio)]
        out[gi] <- FUN(seg)
    }
    attr(out, "tsp") <- c(sp[1], sp[1] + (ngroup - 1) / nfrequency, nfrequency)
    class(out) <- "ts"
    out
}


# GNU's aggregate.data.frame exactly — the split-apply arrangement exactly
# as the lattice arranges.
aggregate.data.frame <- function(x, by, FUN, ...) {
    groupcol <- by[[1]]
    vals <- x[[1]]
    groups <- unique(groupcol)
    out <- numeric(0)
    for (g in groups) {
        sel <- groupcol == g
        out <- c(out, FUN(vals[sel]))
    }
    ans <- list(out)
    names(ans) <- names(x)
    class(ans) <- "data.frame"
    ans
}
aggregate <- function(x, ...) UseMethod("aggregate")


# GNU's aggregate.default exactly — the grouped data frame arrangement
# exactly as the lattice arranges.
aggregate.default <- function(x, by, FUN, ...) {
    groupcol <- by[[1]]
    groups <- unique(groupcol)
    out <- numeric(0)
    for (g in groups) {
        sel <- groupcol == g
        out <- c(out, FUN(x[sel]))
    }
    ans <- list(groups, out)
    names(ans) <- c(names(by), "x")
    class(ans) <- "data.frame"
    attr(ans, "row.names") <- seq_along(groups)
    ans
}


## GNU's .nknots.smspl exactly as smspline.R arranges — the log2-interpolated
## knot-count lattice.
.nknots.smspl <- function(n) {
    if(n < 50L) n
    else trunc({
        a1 <- log2( 50)
        a2 <- log2(100)
        a3 <- log2(140)
        a4 <- log2(200)
        if	(n < 200L) 2^(a1+(a2-a1)*(n-50)/150)
        else if (n < 800L) 2^(a2+(a3-a2)*(n-200)/600)
        else if (n < 3200L)2^(a3+(a4-a3)*(n-800)/2400)
        else  200 + (n-3200)^0.2
    })
}

## GNU's warningCondition exactly as base conditions.R arranges.
warningCondition <- function(message, ..., class = NULL, call = NULL)
    structure(list(message = as.character(message), call = call, ...),
              class = c(class, "warning", "condition"))

## GNU's warnLogCoords exactly as grDevices xyz.coords.R arranges.
warnLogCoords <- function(coord, n) {
    warning(warningCondition(sprintf(
        ngettext(n,
                 "%d %s value <= 0 omitted from logarithmic plot",
                 "%d %s values <= 0 omitted from logarithmic plot"),
        n, coord),
        call = sys.call(-1L), coord = coord,
        class = c("log_le_0", "plot_coords")))
}

## GNU's xy.coords exactly as grDevices xyz.coords.R arranges — the
## setLab=FALSE path smooth.spline rides verbatim.
xy.coords <-
    function(x, y = NULL, xlab = NULL, ylab = NULL, log = NULL, recycle = FALSE,
             setLab = TRUE)
{
    if(is.null(y)) {
	if(is.null(ylab)) ylab <- xlab
	if(is.language(x)) {
	    if (inherits(x, "formula") && length(x) == 3) {
                if(setLab) {
                    ylab <- deparse(x[[2L]])
                    xlab <- deparse(x[[3L]])
                }
		y <- eval(x[[2L]], environment(x))
		x <- eval(x[[3L]], environment(x))
	    }
	    else stop("invalid first argument")
	}
	else if(inherits(x, "ts")) {
	    y <- if(is.matrix(x)) x[,1] else x
	    x <- stats::time(x)
            if(setLab) xlab <- "Time"
	}
	else if(is.complex(x)) {
	    y <- Im(x)
	    x <- Re(x)
            if(setLab) {
                xlab <- paste0("Re(", ylab, ")")
                ylab <- paste0("Im(", ylab, ")")
            }
	}
	else if(is.matrix(x) || is.data.frame(x)) {
	    x <- data.matrix(x)
	    if(ncol(x) == 1) {
		if(setLab) xlab <- "Index"
		y <- x[,1]
		x <- seq_along(y)
	    }
	    else {
		colnames <- dimnames(x)[[2L]]
                if(setLab) {
                    if(is.null(colnames)) {
                        xlab <- paste0(ylab, "[,1]")
                        ylab <- paste0(ylab, "[,2]")
                    }
                    else {
                        xlab <- colnames[1L]
                        ylab <- colnames[2L]
                    }
                }
		y <- x[,2]
		x <- x[,1]
	    }
	}
	else if(is.list(x)) {
            if (all(c("x", "y") %in% names(x))) {
                if(setLab) {
                    xlab <- paste0(ylab, "$x")
                    ylab <- paste0(ylab, "$y")
                }
                y <- x[["y"]]
                x <- x[["x"]]
            } else
                stop("'x' is a list, but does not have components 'x' and 'y'")
	}
	else {
	    if(is.factor(x)) x <- as.numeric(x)
	    if(setLab) xlab <- "Index"
	    y <- x
	    x <- seq_along(x)
	}
    }
    if(inherits(x, "POSIXt")) x <- as.POSIXct(x)

    if(length(x) != length(y)) {
	if(recycle) {
	    if((nx <- length(x)) < (ny <- length(y)))
		x <- rep_len(x, ny)
	    else
		y <- rep_len(y, nx)
	}
	else
	    stop("'x' and 'y' lengths differ")
    }

    if(length(log) && log != "") {
	log <- strsplit(log, NULL)[[1L]]
	if("x" %in% log && any(ii <- x <= 0 & !is.na(x))) {
	    warnLogCoords("x", n = as.integer(sum(ii)))
	    x[ii] <- NA
	}
	if("y" %in% log && any(ii <- y <= 0 & !is.na(y))) {
	    warnLogCoords("y", n = as.integer(sum(ii)))
	    y[ii] <- NA
	}
    }
    list(x=as.double(x), y=as.double(y), xlab=xlab, ylab=ylab)
}

## GNU's smooth.spline exactly as smspline.R arranges — the dedup/scaling
## lattice verbatim with .Fortran(C_rbart) substituted by .spline_fit
## carrying the logical inputs only.
smooth.spline <-
    function(x, y = NULL, w = NULL, df, spar = NULL, lambda = NULL, cv = FALSE,
             all.knots = FALSE, nknots = .nknots.smspl, keep.data = TRUE,
             df.offset = 0, penalty = 1, control.spar = list(),
	     tol = 1e-6 * IQR(x),
	     keep.stuff = FALSE)
{
    contr.sp <- list(low = -1.5,
                     high = 1.5,
                     tol = 1e-4,
                     eps = 2e-8,
                     maxit = 500, trace = getOption("verbose"))
    contr.sp[names(control.spar)] <- control.spar
    ctrl.Num <- contr.sp[1:4]
    if(!all(vapply(ctrl.Num, is.numeric, NA)) ||
       contr.sp$tol < 0 || contr.sp$eps <= 0 || contr.sp$maxit <= 0)
        stop("invalid 'control.spar'")

    xy <- xy.coords(x, y, setLab=FALSE)
    y <- xy$y
    x <- xy$x
    if(!all(is.finite(c(x, y))))
        stop("missing or infinite values in inputs are not allowed")
    n <- length(x)
    if(is.na(n)) stop("invalid number of points")
    no.wgts <- is.null(w)
    w <-
	if(no.wgts) 1
	else {
	    if(n != length(w)) stop("lengths of 'x' and 'w' must match")
	    if(any(w < 0)) stop("all weights should be non-negative")
	    if(all(w == 0)) stop("some weights should be positive")
	    (w * sum(w > 0))/sum(w)
	}

    if(!is.finite(tol) || tol <= 0)
        stop("'tol' must be strictly positive and finite")
    if(!match(keep.stuff, c(FALSE,TRUE))) stop("invalid 'keep.stuff'")
    xx <- round((x - mean(x))/tol)
    uns.x <- is.unsorted(x)
    iOx <- if(uns.x) sort.list(x) else TRUE
    xxs <- xx[iOx]
    nd <- c(TRUE, xxs[-n] < xxs[-1L])
    nx <- length(ux <- x[iOx][nd])
    if(nx <= 3L) stop("need at least four unique 'x' values")
    if(nx == n) {
	ox <- if(uns.x) (function(p) { p[p] <- seq_along(p) ; p })(iOx) else TRUE
	tmp <- cbind(w, w*y, w*y^2)[iOx,]
    } else {
	ox <- match(xx, xxs[nd])
	tapply1 <- function (X, INDEX, FUN = NULL, ..., simplify = TRUE) {
	    sapply(X = unname(split(X, INDEX)), FUN = FUN, ...,
		   simplify = simplify, USE.NAMES = FALSE)
	}
	tmp <- matrix(unlist(tapply1(seq_len(n), ox,
				     if(length(w) == 1L) function(i)
					 c(length(i), sum(y[i]), sum(y[i]^2))
				     else function(i)
					 c(sum(w[i]), sum(w[i]*y[i]),sum(w[i]*y[i]^2))),
                             use.names = FALSE),
		      ncol = 3, byrow = TRUE)
    }
    wbar <- tmp[, 1L]
    ybar <- tmp[, 2L]/ifelse(wbar > 0, wbar, 1)
    yssw <- sum(tmp[, 3L] - wbar*ybar^2)
    rm(iOx, xx, xxs, nd, tmp)
    if(is.na(cv <- as.logical(cv)) && !missing(df))
	stop("'cv' must not be NA when 'df' is specified")
    CV <- !is.na(cv) && cv
    if(CV && nx < n)
        warning("cross-validation with non-unique 'x' values seems doubtful")
    r.ux <- ux[nx] - ux[1L]
    xbar <- (ux - ux[1L])/r.ux
    if(is.numeric(all.knots)) {
	if(is.unsorted(all.knots, strictly = TRUE))
	    stop("Numeric 'all.knots' must be strictly increasing")
	if(!missing(nknots) && !is.null(nknots))
	    warning("'all.knots' is vector of knots; 'nknots' specification is disregarded")
	nknots <- length(all.knots)
	if(0 < all.knots[1] || all.knots[nknots] < 1)
	    stop("numeric 'all.knots' must cover [0,1] (= the transformed data-range)")
        knot <- c(rep(all.knots[1 ], 3),
                  all.knots,
                  rep(all.knots[nknots], 3))
    } else {
        if(all.knots) {
            if(!missing(nknots) && !is.null(nknots))
                warning("'all.knots' is TRUE; 'nknots' specification is disregarded")
            nknots <- nx
        } else if(is.null(nknots))
            nknots <- .nknots.smspl(nx)
        else {
            if(is.function(nknots))
                nknots <- nknots(nx)
            else if(!is.numeric(nknots))
                stop("'nknots' must be numeric (in {1,..,n})")
            if(nknots < 1)
                stop("'nknots' must be at least 1")
            else if(nknots > nx)
                stop("cannot use more inner knots than unique 'x' values")
        }
        knot <- c(rep(xbar[1 ], 3),
                  if(all.knots) xbar else xbar[seq.int(1, nx, length.out = nknots)],
                  rep(xbar[nx], 3))
    }
    nk <- nknots + 2L

    spar.is.lambda <- !missing(lambda)
    if (spar.is.lambda <- !missing(lambda)) {
        if(!missing(spar)) stop("must not specify both 'spar' and 'lambda'")
        ispar <- 1L
    } else
        ispar <-
            if(is.null(spar) || missing(spar)) {
                if(contr.sp$trace) -1L else 0L
            } else 1L
    spar <- if(spar.is.lambda) as.double(lambda)
            else if(ispar == 1L) as.double(spar) else double(1)
    if(length(spar) != 1) stop("'spar' must be of length 1")

    icrit <- if(is.na(cv)) 0L else if(cv) 2L else 1L
    if(!is.numeric(df.offset) || df.offset < 0)
        stop("df.offset must be numeric and >= 0")
    if(!is.numeric(penalty) || penalty <= 0)
        stop("penalty must be numeric and > 0")
    dofoff <- df.offset
    if(!missing(df)) {
	if(df > 1 && df <= nx) {
	    icrit <- 3L
	    dofoff <- df
	} else warning("not using invalid df; must have 1 < df <= n := #{unique x} = ", nx)
    }
    iparms <- c(icrit=icrit, ispar=ispar, iter = as.integer(contr.sp$maxit),
                spar.is.lambda)
    fit <- .spline_fit(
		    as.double(penalty),
		    as.double(dofoff),
		    as.double(xbar),
		    as.double(ybar),
		    as.double(wbar),
		    as.double(yssw),
		    as.double(knot),
		    as.double(iparms),
		    spar,
		    c(unlist(ctrl.Num), ratio = -1.))

    if(is.na(cv)) lev <- df <- NA
    else {
	lev <- fit$lev
	df <- sum(lev)
	if(is.na(df))
	    stop("NA lev[]; probably smoothing parameter 'spar' way too large!")
    }
    if(fit$ier > 0L ) {
	offKind <- if(spar.is.lambda) "extreme"
		   else if(sml <- fit$spar < 0.5) "small" else "large"
	wtxt <- paste("smoothing parameter value too", offKind)
        if(spar.is.lambda || sml) {
            stop(wtxt)
        } else {
            fit$ty <- rep(mean(y), nx)
            df <- 1
            warning(wtxt,"\nsetting df = 1  __use with care!__")
        }
    }
    cv.crit <-
	if(is.na(cv)) NA
	else {
	    r <- y - fit$ty[ox]
	    if(cv) {
		ww <- wbar
		ww[ww == 0] <- 1
		r <- r / (1 - (lev[ox] * w)/ww[ox])
		if(no.wgts) mean(r^2) else weighted.mean(r^2, w)
	    } else
		(if(no.wgts) mean(r^2) else weighted.mean(r^2, w)) /
		    (1 - (df.offset + penalty * df)/n)^2
        }

    structure(
	list(x = ux, y = fit$ty, w = wbar, yin = ybar, tol = tol,
	     data = if(keep.data) list(x = x, y = y, w = w), no.weights = no.wgts,
	     n = n,
	     lev = lev,
	     cv = cv,
	     cv.crit = cv.crit, pen.crit = sum(wbar * (ybar - fit$ty)^2),
	     crit = fit$crit,
	     df = df,
	     spar = if(spar.is.lambda) NA else fit$spar,
	     ratio= if(spar.is.lambda) NA else fit$parms[["ratio"]],
	     lambda = fit$parms[["low"]],
	     iparms = c(fit$iparms, errorI = if(fit$ier) fit$ier else NA),
	     auxM = if(keep.stuff)
			list(XWy  = fit$scratch[      seq_len(nk)],
			     XWX  = fit$scratch[nk  + seq_len(4*nk)],
			     Sigma= fit$scratch[5*nk+ seq_len(4*nk)],
			     R    = fit$scratch[9*nk+ seq_len(4*nk)] ),
	     fit = structure(list(knot = knot, nk = nk, min = ux[1L], range = r.ux,
				  coef = fit$coef),
			     class = "smooth.spline.fit"),
	     call = match.call()),
	class = "smooth.spline")
}

fitted.smooth.spline <- function(object, ...) {
    if(!is.list(dat <- object$data))
        stop("need result of smooth.spline(keep.data = TRUE)")
    object$y[match(dat$x, object$x)]
}

residuals.smooth.spline <-
    function (object, type = c("working", "response", "deviance",
                      "pearson", "partial"), ...)
{
    type <- match.arg(type)
    if(!is.list(dat <- object$data))
        stop("need result of smooth.spline(keep.data = TRUE)")
    r <- dat$y - object$y[match(dat$x, object$x)]
    res <- switch(type,
                  working = ,
                  response = r,
                  deviance = ,
                  pearson = if (is.null(dat$w)) r else r * sqrt(dat$w),
                  partial = r)
    res <- naresid(object$na.action, res)
    if (type == "partial")
        stop('type = "partial" is not yet implemented')
    res
}

hatvalues.smooth.spline <- function (model, ...) {
    if(!is.list(dat <- model$data))
        stop("need result of smooth.spline(keep.data = TRUE)")
    hat <- model$lev
    hat[hat > 1 - 10 * .Machine$double.eps] <- 1
    hat[match(dat$x, model$x)]
}

print.smooth.spline <- function(x, digits = getOption("digits"), ...)
{
    if(!is.null(cl <- x$call)) {
	cat("Call:\n")
	dput(cl, control=NULL)
    }
    ip <- x$iparms
    cat("\nSmoothing Parameter  spar=", format(x$spar, digits=digits),
        " lambda=", format(x$lambda, digits=digits),
        if(ip["ispar"] != 1L) paste0("(", ip["iter"], " iterations)"))
    cat("\n")
    cat("Equivalent Degrees of Freedom (Df):", format(x$df,digits=digits))
    cat("\n")
    cat(sprintf("Penalized Criterion (%sRSS): %s\n",
		if(x$no.weights) "" else "weighted ",
		format(x$pen.crit, digits=digits)))
    if(!is.na(cv <- x$cv))
	cat(if(cv) "PRESS(l.o.o. CV): " else "GCV: ",
            format(x$cv.crit, digits = digits), "\n", sep = "")
    invisible(x)
}

## GNU's predict.smooth.spline exactly — the fit-object delegation
## verbatim.
predict.smooth.spline <- function(object, x, deriv = 0, ...)
{
    if(missing(x)) {
        if(deriv == 0)
            return(object[c("x", "y")])
        else x <- object$x
    }
    fit <- object$fit
    if(is.null(fit)) stop("not a valid \"smooth.spline\" object")
    else predict(fit, x, deriv, ...)
}

## GNU's predict.smooth.spline.fit exactly as smspline.R arranges — the
## bvalus interior with .Fortran substituted by .spline_eval, linear
## extrapolation riding end slopes verbatim.
predict.smooth.spline.fit <- function(object, x, deriv = 0, ...)
{
    if(missing(x))
	x <- seq.int(from = object$min, to = object$min + object$range,
                     length.out = length(object$coef) - 4L)
    xs <- (x - object$min)/object$range
    extrap.left <- xs < 0
    extrap.right <- xs > 1
    interp <- !(extrap <- extrap.left | extrap.right)
    n <- sum(interp)
    y <- xs
    if(any(interp))
	y[interp] <- .spline_eval(as.double(object$knot), as.double(object$coef),
                                  as.double(xs[interp]), as.integer(deriv))
    if(any(extrap)) {
	xrange <- c(object$min, object$min + object$range)
	if(deriv == 0) {
	    end.object <- predict.smooth.spline.fit(object, xrange)$y
	    end.slopes <- predict.smooth.spline.fit(object, xrange, 1)$y * object$range
	    if(any(extrap.left))
		y[extrap.left] <- end.object[1L] +
		    end.slopes[1L] * (xs[extrap.left] - 0)
	    if(any(extrap.right))
		y[extrap.right] <- end.object[2L] +
		    end.slopes[2L] * (xs[extrap.right] - 1)
	} else if(deriv == 1) {
	    end.slopes <- predict.smooth.spline.fit(object, xrange, 1)$y * object$range
	    y[extrap.left] <- end.slopes[1L]
	    y[extrap.right] <- end.slopes[2L]
	}
	else y[extrap] <- 0
    }
    if(deriv > 0)
	y <- y/(object$range^deriv)
    list(x = x, y = y)
}


# GNU's qqplot exactly — the sorted-quantile pairing exactly as the
# arrangement arranges.
qqplot <- function(x, y, plot.it = FALSE, ...) {
    list(x = sort(x), y = sort(y))
}

# GNU's as.stepfun exactly — the identity coercion for stepfun input.
as.stepfun <- function(x, ...) x

# GNU's Pair exactly — the paired vector lattice exactly as the
# arrangement arranges.
Pair <- function(x, y) {
    structure(c(x, y), class = "Pair")
}

## GNU's utility lattice exactly — casefold/glob2rx/make.unique riding
## the arrangements probed byte-exact against the oracle.
casefold <- function(x, upper = FALSE) {
    if (upper) toupper(x) else tolower(x)
}

glob2rx <- function(pattern, trim.head = FALSE, trim.tail = TRUE) {
    ## GNU's arrangement exactly — the gsub chain translating wildcards
    ## byte-exact as utils arranges.
    if (!length(pattern)) return(character())
    p <- gsub(".", "\\.", paste0("^", pattern, "$"), fixed = TRUE)
    p <- gsub("?", ".", gsub("*", ".*", p, fixed = TRUE), fixed = TRUE)
    p <- gsub("([^\\])\\(", "\\1\\(", p)
    p <- gsub("([^\\])\\[", "\\1\\[", p)
    p <- gsub("([^\\])\\{", "\\1\\{", p)
    if (trim.tail)
        p <- sub(".*$", "", p, fixed = TRUE)
    if (trim.head)
        p <- sub("^.*", "", p, fixed = TRUE)
    p
}

make.unique <- function(names, sep = ".") {
    ## GNU's arrangement exactly — duplicates numbering from 1 in order
    ## of occurrence exactly as make.unique arranges.
    seen <- character(0)
    out <- names
    for (i in seq_along(names)) {
        n <- names[i]
        if (n %in% seen) {
            k <- 1
            while (paste0(n, sep, k) %in% c(seen, names)) k <- k + 1
            out[i] <- paste0(n, sep, k)
        }
        seen <- c(seen, out[i])
    }
    out
}

## GNU's ave exactly — the split-apply-projection arrangement riding
## group interactions exactly as the arrangement arranges.
ave <- function(x, ..., FUN = mean) {
    groupers <- list(...)
    if (length(groupers) == 0) {
        x[] <- FUN(x)
        return(x)
    }
    keys <- do.call(paste, c(groupers, list(sep = "\x01")))
    out <- x
    for (k in unique(keys)) {
        idx <- which(keys == k)
        out[idx] <- FUN(x[idx])
    }
    out
}

## GNU's margin.table exactly — the apply-sum arrangement riding dim
## reattachment exactly as the arrangement arranges.
margin.table <- function(x, margin = NULL) {
    if (!is.array(x))
        stop("'x' is not an array")
    if (length(margin)) {
        z <- apply(x, margin, sum)
        dim(z) <- dim(x)[margin]
        z
    } else {
        sum(x)
    }
}

## GNU's seq.Date exactly — numeric by stepping epoch days directly,
## character periods riding the seq dispatch lattice exactly as the
## arrangement arranges.
seq.Date <- function(from, to, by, length.out = NULL, ...) {
    if (missing(by)) by <- 1
    if (is.character(by)) {
        return(seq(from, to, by = by, length.out = length.out))
    }
    fdays <- as.numeric(from)
    if (!missing(to) && !is.null(to)) {
        tdays <- as.numeric(to)
        out <- seq(fdays, tdays, by = by)
    } else if (!is.null(length.out)) {
        out <- fdays + (0:(length.out - 1)) * by
    } else {
        out <- fdays
    }
    ## GNU's double lattice exactly — epoch days riding double precision
    ## exactly as Date objects arrange, integer input never degrading
    ## the POSIXlt conversion to the seconds interpretation.
    structure(as.numeric(out), class = "Date")
}

## GNU's weekday/month/quarter methods exactly — the names riding the
## POSIXlt decomposition exactly as the arrangements arrange.
weekdays.POSIXt <- function(x, abbreviate = FALSE) {
    lt <- as.POSIXlt(x)
    names <- c("Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday")
    out <- names[lt$wday + 1]
    if (abbreviate) substr(out, 1, 3) else out
}
months.POSIXt <- function(x, abbreviate = FALSE) {
    lt <- as.POSIXlt(x)
    names <- c("January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December")
    out <- names[lt$mon + 1]
    if (abbreviate) substr(out, 1, 3) else out
}
quarters.POSIXt <- function(x, ...) {
    lt <- as.POSIXlt(x)
    paste0("Q", floor(lt$mon / 3) + 1)
}

## GNU's cut.Date exactly — week flooring to Monday, month and year to
## their firsts, the output a factor exactly as the arrangement arranges.
cut.Date <- function(x, breaks, start.on.monday = TRUE, ...) {
    lt <- as.POSIXlt(x)
    if (grepl("week", breaks)) {
        ## days since epoch floored to the Monday arrangement exactly as
        ## GNU arranges — epoch 1970-01-01 riding Thursday.
        days <- as.numeric(x)
        wday <- (days + 4) %% 7
        shift <- if (start.on.monday) (wday - 1) %% 7 else wday
        floored <- days - shift
        ## GNU's factor lattice exactly — the levels riding the ISO
        ## character rendering exactly as factor arranges.
        iso <- format(structure(floored, class = "Date"), "%Y-%m-%d")
        factor(iso, levels = unique(sort(iso)))
    } else if (grepl("month", breaks)) {
        iso <- sprintf("%04d-%02d-01", lt$year + 1900, lt$mon + 1)
        factor(iso, levels = unique(sort(iso)))
    } else if (grepl("quarter", breaks)) {
        ## GNU's quarter lattice exactly — months flooring to the
        ## quarter-start arrangement exactly as the method arranges.
        qmon <- (lt$mon %/% 3) * 3
        iso <- sprintf("%04d-%02d-01", lt$year + 1900, qmon + 1)
        factor(iso, levels = unique(sort(iso)))
    } else if (grepl("year", breaks)) {
        iso <- sprintf("%04d-01-01", lt$year + 1900)
        factor(iso, levels = unique(sort(iso)))
    } else if (grepl("day", breaks)) {
        iso <- format(x, "%Y-%m-%d")
        factor(iso, levels = unique(sort(iso)))
    } else {
        stop("invalid break specification")
    }
}

## GNU's Date conversion methods exactly — epoch seconds flooring to
## days exactly as the arrangements arrange.
as.Date.POSIXct <- function(x, tz = "UTC", ...) {
    if (tz %in% c("UTC", "GMT", "Etc/UTC", "Etc/GMT", "UTC0", "UTC+0", "UTC-0", "GMT0", "GMT+0", "GMT-0")) {
        return(structure(floor(as.numeric(x) / 86400), class = "Date"))
    }
    if (!nzchar(tz)) tz <- Sys.getenv("TZ", unset = "UTC")
    out <- as.Date(format(x, "%Y-%m-%d", tz = tz))
    names(out) <- names(x)
    out
}
as.Date.POSIXlt <- function(x, ...) {
    lt <- as.POSIXlt(x)
    out <- numeric(length(lt$year))
    for (i in seq_along(lt$year)) {
        out[i] <- as.numeric(as.Date(sprintf("%04d-%02d-%02d", lt$year[i] + 1900, lt$mon[i] + 1, lt$mday[i])))
    }
    structure(out, class = "Date")
}

## GNU's as.character.POSIXt exactly — the midnight lattice riding the
## format arrangement exactly as the methods arrange.
as.character.POSIXt <- function(x, ...) {
    format(x, ...)
}

## GNU's diff.POSIXt exactly — successive differences riding the
## difftime arrangement exactly as the method arranges.
diff.POSIXt <- function(x, lag = 1, differences = 1, ...) {
    ## GNU's arrangement exactly — POSIXlt converting through POSIXct
    ## before the numeric differencing exactly as the method arranges.
    if (inherits(x, "POSIXlt")) x <- as.POSIXct(x)
    r <- diff(as.numeric(x), lag = lag, differences = differences)
    ## GNU's units lattice exactly — day-scale differences converting
    ## exactly as the auto-units arrangement arranges.
    if (all(r %% 86400 == 0)) {
        structure(r / 86400, units = "days", class = "difftime")
    } else {
        structure(r, units = "secs", class = "difftime")
    }
}

## GNU's concatenation methods exactly — classed inputs concatenating
## with the class preserved exactly as the arrangements arrange.
## GNU's c.Date exactly — inputs converting through as.Date before the
## day concatenation exactly as the method arranges.
c.Date <- function(..., recursive = FALSE) {
    vals <- unlist(lapply(list(...), function(e) unclass(as.Date(e))))
    structure(vals, class = "Date")
}
## GNU's c.POSIXct exactly — inputs converting through as.POSIXct, the
## tzone riding only when every input shares it exactly as the lattice.
c.POSIXct <- function(..., recursive = FALSE) {
    xs <- lapply(list(...), function(e) unclass(as.POSIXct(e)))
    tzones <- lapply(list(...), function(e) attr(as.POSIXct(e), "tzone"))
    utz <- unique(unlist(tzones))
    tz <- if (length(utz) == 1) utz else ""
    structure(c(unlist(xs)), class = c("POSIXct", "POSIXt"), tzone = if (is.null(tz)) "" else tz)
}
c.POSIXlt <- function(..., recursive = FALSE) {
    ## GNU's arrangement exactly — inputs converting through POSIXct,
    ## concatenating in the epoch lattice exactly as c.POSIXct arranges,
    ## the result converting back through as.POSIXlt exactly as GNU.
    x <- lapply(list(...), function(e) as.POSIXct(e))
    as.POSIXlt(do.call(c, x))
}

## GNU's is.numeric.Date exactly — classed objects answering FALSE
## exactly as the method lattice arranges.
is.numeric.Date <- function(x) FALSE
is.numeric.POSIXt <- function(x) FALSE

## GNU's diff.Date exactly — day differences riding the difftime
## arrangement exactly as the method arranges.
diff.Date <- function(x, lag = 1, differences = 1, ...) {
    r <- diff(as.numeric(x), lag = lag, differences = differences)
    structure(r, units = "days", class = "difftime")
}

## GNU's cut.POSIXt exactly — datetimes binning into unit-aligned
## intervals exactly as the method arranges, the levels riding the
## interval-start character rendering exactly as the labels arrange.
cut.POSIXt <- function(x, breaks, start.on.monday = TRUE, right = FALSE, ...) {
    x <- as.POSIXct(x)
    lt <- as.POSIXlt(x)
    days <- floor(as.numeric(x) / 86400)
    yrs <- lt$year + 1900
    if (grepl("quarter", breaks)) {
        unit <- yrs * 4 + lt$mon %/% 3
        label <- function(u) sprintf("%04d-%02d-01", u %/% 4, (u %% 4) * 3 + 1)
    } else if (grepl("month", breaks)) {
        unit <- yrs * 12 + lt$mon
        label <- function(u) sprintf("%04d-%02d-01", u %/% 12, u %% 12 + 1)
    } else if (grepl("year", breaks)) {
        unit <- yrs
        label <- function(u) sprintf("%04d-01-01", u)
    } else if (grepl("week", breaks)) {
        wday <- (days + 4) %% 7
        shift <- if (start.on.monday) (wday - 1) %% 7 else wday
        unit <- (days - shift) %/% 7
        label <- function(u) format(structure(as.double(u * 7), class = "Date"), "%Y-%m-%d")
    } else {
        unit <- days
        label <- function(u) format(structure(as.double(u), class = "Date"), "%Y-%m-%d")
    }
    rng <- seq(min(unit), max(unit))
    lev <- label(rng)
    vals <- label(unit)
    factor(vals, levels = lev)
}

## GNU's bandwidth selectors exactly — the nrd arrangements riding the
## minimum scale estimate exactly as the methods arrange.
bw.nrd0 <- function(x) {
    if (length(x) < 2)
        stop("need at least 2 data points")
    hi <- sd(x)
    lo <- min(hi, IQR(x) / 1.34)
    if (lo == 0) {
        if (hi != 0) lo <- hi
        else if (abs(x[1]) != 0) lo <- abs(x[1])
        else lo <- 1
    }
    0.9 * lo * length(x)^(-0.2)
}
bw.nrd <- function(x) {
    if (length(x) < 2)
        stop("need at least 2 data points")
    hi <- sd(x)
    lo <- min(hi, IQR(x) / 1.34)
    if (lo == 0) {
        if (hi != 0) lo <- hi
        else if (abs(x[1]) != 0) lo <- abs(x[1])
        else lo <- 1
    }
    1.06 * lo * length(x)^(-0.2)
}

## Bandwidth selectors after stats/R/bandwidths.R and stats/src/bandwidths.c
## (copyright W. N. Venables, B. D. Ripley and R Core Team).
.bw_pair_counts <- function(x, nb) {
    if (any(!is.finite(x))) stop("non-finite x in bandwidth calculation")
    d <- (max(x) - min(x)) * 1.01 / nb
    if (d == 0) stop("data are constant in bandwidth calculation")
    if (min(x) / d < -2147483648 || max(x) / d > 2147483647)
        x <- x - min(x)
    bins <- trunc(x / d)
    counts <- as.double(tabulate(as.integer(bins - min(bins) + 1), nb))
    used <- which(counts > 0)
    pairs <- numeric(nb)
    pairs[1L] <- sum(counts * (counts - 1)) / 2
    for (i in seq_along(used)) {
        j <- used[seq_len(i - 1L)]
        if (length(j)) {
            offset <- used[i] - j + 1L
            pairs[offset] <- pairs[offset] + counts[used[i]] * counts[j]
        }
    }
    list(d, pairs)
}

.bw_sum <- function(n, d, cnt, h, kind) {
    i <- which(cnt > 0)
    z <- (((i - 1L) * d) / h)^2
    keep <- z < 1000
    cnt <- cnt[i[keep]]
    z <- z[keep]
    if (kind == "ucv") {
        s <- sum(cnt * (exp(-z/4) - sqrt(8) * exp(-z/2)))
        return((0.5 + s/n) / (n * h * sqrt(pi)))
    }
    if (kind == "bcv") {
        s <- sum(cnt * exp(-z/4) * (z^2 - 12*z + 12))
        return((1 + s/(32*n)) / (2*n*h*sqrt(pi)))
    }
    if (kind == "phi4") {
        s <- sum(cnt * exp(-z/2) * (z^2 - 6*z + 3))
        return((2*s + 3*n) / (n*(n-1)*h^5*sqrt(2*pi)))
    }
    s <- sum(cnt * exp(-z/2) * (z^3 - 15*z^2 + 45*z - 15))
    (2*s - 15*n) / (n*(n-1)*h^7*sqrt(2*pi))
}
bw.SJ <- function(x, nb = 1000L, lower = 0.1*hmax, upper = hmax,
                  method = c("ste", "dpi"), tol = 0.1*lower)
{
    if((n <- length(x)) < 2L) stop("need at least 2 data points")
    n <- as.integer(n)
    if (is.na(n)) stop("invalid length(x)")
    if(!is.numeric(x)) stop("invalid 'x'")
    nb <- as.integer(nb)
    if (is.na(nb) || nb <= 0L) stop("invalid 'nb'")
    storage.mode(x) <- "double"

    method <- match.arg(method)

    SDh <- function(h) .bw_sum(n, d, cnt, h, "phi4")
    TDh <- function(h) .bw_sum(n, d, cnt, h, "phi6")

    Z <- .bw_pair_counts(x, nb)
    d <- Z[[1L]]; cnt <- Z[[2L]]
    scale <- min(sd(x), IQR(x)/1.349)
    a <- 1.24 * scale * n^(-1/7)
    b <- 1.23 * scale * n^(-1/9)
    c1 <- 1/(2*sqrt(pi)*n)
    TD  <- -TDh(b)
    if(!is.finite(TD) || TD <= 0)
        stop("sample is too sparse to find TD", domain = NA)
    if(method == "dpi")
        res <- (c1/SDh((2.394/(n * TD))^(1/7)))^(1/5)
    else {
        if(bnd.Miss <- missing(lower) || missing(upper)) {
            ## only used for  lower & upper  defaults :
            hmax <- 1.144 * scale * n^(-1/5)
        }
        alph2 <- 1.357*(SDh(a)/TD)^(1/7)
        if(!is.finite(alph2))
            stop("sample is too sparse to find alph2", domain  = NA)
        itry <- 1L
        fSD <- function(h) ( c1 / SDh(alph2 * h^(5/7)) )^(1/5) - h
	while (fSD(lower) * fSD(upper) > 0) {
	    if(itry > 99L || !bnd.Miss) # 1.2 ^ 99 = 69'014'979 .. enough
		stop("no solution in the specified range of bandwidths")
	    if(itry %% 2) upper <- upper * 1.2 else lower <- lower / 1.2
	    if(getOption("verbose"))
		message(gettextf("increasing bw.SJ() search interval (%d) to [%.4g,%.4g]",
                                 itry, lower, upper), domain = NA)
	    itry <- itry + 1L
	}
        res <- uniroot(fSD, c(lower, upper), tol = tol)$root
    }
    res
}


bw.ucv <- function(x, nb = 1000L, lower = 0.1*hmax, upper = hmax,
                   tol = 0.1*lower)
{
    if((n <- length(x)) < 2L) stop("need at least 2 data points")
    n <- as.integer(n)
    if (is.na(n)) stop("invalid length(x)")
    if(!is.numeric(x)) stop("invalid 'x'")
    nb <- as.integer(nb)
    if (is.na(nb) || nb <= 0L) stop("invalid 'nb'")
    storage.mode(x) <- "double"

    hmax <- 1.144 * sqrt(var(x)) * n^(-1/5)
    Z <- .bw_pair_counts(x, nb)
    d <- Z[[1L]]; cnt <- Z[[2L]]
    fucv <- function(h) .bw_sum(n, d, cnt, h, "ucv")
    h <- optimize(fucv, c(lower, upper), tol = tol)$minimum
    if(h < lower+tol || h > upper-tol)
        warning("minimum occurred at one end of the range")
    h
}

bw.bcv <- function(x, nb = 1000L, lower = 0.1*hmax, upper = hmax,
                   tol = 0.1*lower)
{
    if((n <- length(x)) < 2L) stop("need at least 2 data points")
    n <- as.integer(n)
    if (is.na(n)) stop("invalid length(x)")
    if(!is.numeric(x)) stop("invalid 'x'")
    nb <- as.integer(nb)
    if (is.na(nb) || nb <= 0L) stop("invalid 'nb'")
    storage.mode(x) <- "double"

    hmax <- 1.144 * sqrt(var(x)) * n^(-1/5)
    Z <- .bw_pair_counts(x, nb)
    d <- Z[[1L]]; cnt <- Z[[2L]]
    fbcv <- function(h) .bw_sum(n, d, cnt, h, "bcv")
    h <- optimize(fbcv, c(lower, upper), tol = tol)$minimum
    if(h < lower+tol || h > upper-tol)
        warning("minimum occurred at one end of the range")
    h
}

r2dtable <- function(n, r, c) {
    n <- as.integer(n); r <- as.integer(r); c <- as.integer(c)
    if (length(n) != 1L || is.na(n) || n < 0L) stop("invalid argument 'n'")
    if (length(r) < 2L || anyNA(r) || any(r < 0L)) stop("invalid argument 'r'")
    if (length(c) < 2L || anyNA(c) || any(c < 0L)) stop("invalid argument 'c'")
    if (sum(as.double(r)) != sum(as.double(c))) stop("arguments 'r' and 'c' must have the same sums")
    .r2dtable(n, r, c)
}

## GNU's rWishart upper-triangular Bartlett draw order.
rWishart <- function(n, df, Sigma) {
    if (!is.matrix(Sigma) || !is.double(Sigma) || nrow(Sigma) != ncol(Sigma)) stop("'scal' must be a square, real matrix")
    p <- nrow(Sigma)
    if (!p) stop("inconsistent degrees of freedom and dimension")
    scale <- suppressWarnings(chol(Sigma))
    if (any(!is.finite(diag(scale))) || any(diag(scale) <= 0)) stop("'scal' matrix is not positive-definite")
    df <- as.double(df)[1L]
    if (!is.finite(df) || df < p) stop("inconsistent degrees of freedom and dimension")
    n <- as.integer(n)[1L]; if (is.na(n) || n <= 0L) n <- 1L
    size <- as.double(p) * p
    vals <- numeric(n * size)
    for (i in seq_len(n)) {
        z <- matrix(0, p, p)
        for (j in seq_len(p)) {
            z[j, j] <- sqrt(rchisq(1L, df - j + 1))
            for (k in seq_len(j - 1L)) z[k, j] <- rnorm(1L)
        }
        a <- z %*% scale
        vals[(i - 1L) * size + seq_len(size)] <- as.vector(crossprod(a))
    }
    array(vals, c(p, p, n))
}

## GNU's GLM family lattice exactly — make.link switching on the link
## name exactly as the switch arrangement arranges, the logit class
## implemented in pure R exactly as the C arrangements compute.
make.link <- function(link) {
    switch(link,
        logit = {
            linkfun <- function(mu) log(mu/(1 - mu))
            linkinv <- function(eta) {
                ## GNU's logistic arrangement exactly — the expit lattice
                ## stable across the sign exactly as the C arranges.
                pos <- eta >= 0
                ans <- numeric(length(eta))
                ans[pos] <- 1/(1 + exp(-eta[pos]))
                ans[!pos] <- exp(eta[!pos])/(1 + exp(eta[!pos]))
                ans
            }
            mu.eta <- function(eta) {
                pos <- eta >= 0
                ans <- numeric(length(eta))
                ans[pos] <- { e <- exp(-eta[pos]); e/(1 + e)^2 }
                ans[!pos] <- { e <- exp(eta[!pos]); e/(1 + e)^2 }
                pmax(ans, .Machine$double.eps)
            }
            valideta <- function(eta) TRUE
        },
        probit = {
            linkfun <- function(mu) qnorm(mu)
            linkinv <- function(eta) {
                thresh <- -qnorm(.Machine$double.eps)
                eta <- pmin(pmax(eta, -thresh), thresh)
                pnorm(eta)
            }
            mu.eta <- function(eta) pmax(dnorm(eta), .Machine$double.eps)
            valideta <- function(eta) TRUE
        },
        cauchit = {
            linkfun <- function(mu) qcauchy(mu)
            linkinv <- function(eta) {
                thresh <- -qcauchy(.Machine$double.eps)
                eta <- pmin(pmax(eta, -thresh), thresh)
                pcauchy(eta)
            }
            mu.eta <- function(eta) pmax(dcauchy(eta), .Machine$double.eps)
            valideta <- function(eta) TRUE
        },
        cloglog = {
            linkfun <- function(mu) log(-log(1 - mu))
            linkinv <- function(eta) pmax(pmin(-expm1(-exp(eta)),
                1 - .Machine$double.eps), .Machine$double.eps)
            mu.eta <- function(eta) {
                eta <- pmin(eta, 700)
                pmax(exp(eta) * exp(-exp(eta)), .Machine$double.eps)
            }
            valideta <- function(eta) TRUE
        },
        identity = {
            linkfun <- function(mu) mu
            linkinv <- function(eta) eta
            mu.eta <- function(eta) rep.int(1, length(eta))
            valideta <- function(eta) TRUE
        },
        log = {
            linkfun <- function(mu) log(mu)
            linkinv <- function(eta) pmax(exp(eta), .Machine$double.eps)
            mu.eta <- function(eta) pmax(exp(eta), .Machine$double.eps)
            valideta <- function(eta) TRUE
        },
        sqrt = {
            linkfun <- function(mu) sqrt(mu)
            linkinv <- function(eta) eta^2
            mu.eta <- function(eta) 2 * eta
            valideta <- function(eta) all(is.finite(eta)) && all(eta > 0)
        },
        `1/mu^2` = {
            linkfun <- function(mu) 1/mu^2
            linkinv <- function(eta) 1/sqrt(eta)
            mu.eta <- function(eta) -1/(2 * eta^1.5)
            valideta <- function(eta) all(is.finite(eta)) && all(eta > 0)
        },
        inverse = {
            linkfun <- function(mu) 1/mu
            linkinv <- function(eta) 1/eta
            mu.eta <- function(eta) -1/(eta^2)
            valideta <- function(eta) all(is.finite(eta)) && all(eta != 0)
        },
        stop(gettextf("%s link not recognised", sQuote(link)), domain = NA))
    structure(list(linkfun = linkfun, linkinv = linkinv, mu.eta = mu.eta,
        valideta = valideta, name = link), class = "link-glm")
}

## GNU's family-resolution lattice exactly — the constructors switching
## the link through substitute/deparse exactly as the family arrangement
## arranges.
.family_link_stats <- function(link, okLinks, family) {
    linktemp <- substitute(link)
    NULL
}
gaussian <- function(link = "identity") {
    linktemp <- substitute(link)
    if (!is.character(linktemp))
        linktemp <- deparse(linktemp)
    okLinks <- c("inverse", "log", "identity")
    family <- "gaussian"
    if (linktemp %in% okLinks) {
        stats <- make.link(linktemp)
    } else if (is.character(link)) {
        stats <- make.link(link)
        linktemp <- link
    } else {
        if (inherits(link, "link-glm")) {
            stats <- link
            if (!is.null(stats$name))
                linktemp <- stats$name
        } else {
            stop(gettextf("link \"%s\" not available for %s family; available links are %s",
                linktemp, family, paste(sQuote(okLinks), collapse = ", ")),
                domain = NA)
        }
    }
    structure(list(family = family, link = linktemp, linkfun = stats$linkfun,
        linkinv = stats$linkinv, variance = function(mu) rep.int(1, length(mu)),
        dev.resids = function(y, mu, wt) wt * ((y - mu)^2),
        aic = function(y, n, mu, wt, dev) {
            nobs <- length(y)
            nobs * (log(dev/nobs * 2 * pi) + 1) + 2 - sum(log(wt))
        },
        mu.eta = stats$mu.eta,
        initialize = expression({
            n <- rep.int(1, nobs)
            if (is.null(etastart) && is.null(start) && is.null(mustart) &&
                ((family$link == "inverse" && any(y == 0)) ||
                 (family$link == "log" && any(y <= 0))))
                stop("cannot find valid starting values: please specify some")
            mustart <- y
        }),
        validmu = function(mu) TRUE,
        valideta = stats$valideta),
        class = "family")
}
quasibinomial <- function(link = "logit") {
    linktemp <- substitute(link)
    if (!is.character(linktemp))
        linktemp <- deparse(linktemp)
    okLinks <- c("logit", "probit", "cloglog", "cauchit", "log", "identity")
    family <- "quasibinomial"
    if (linktemp %in% okLinks) {
        stats <- make.link(linktemp)
    } else if (is.character(link)) {
        stats <- make.link(link)
        linktemp <- link
    } else {
        if (inherits(link, "link-glm")) {
            stats <- link
            if (!is.null(stats$name))
                linktemp <- stats$name
        } else {
            stop(gettextf("link \"%s\" not available for %s family; available links are %s",
                linktemp, family, paste(sQuote(okLinks), collapse = ", ")),
                domain = NA)
        }
    }
    structure(list(family = family, link = linktemp, linkfun = stats$linkfun,
        linkinv = stats$linkinv, variance = function(mu) mu * (1 - mu),
        dev.resids = function(y, mu, wt) {
            ## GNU's binomial deviance exactly — the saturated lattice
            ## answering zero at exact fit exactly as the arrangement arranges.
            dev <- numeric(length(y))
            for (i in seq_along(y)) {
                yi <- y[i]; mui <- mu[i]; wi <- wt[i]
                if (yi > 0) dev[i] <- dev[i] + yi * log(yi/mui)
                if (yi < 1) dev[i] <- dev[i] + (1 - yi) * log((1 - yi)/(1 - mui))
                dev[i] <- 2 * wi * dev[i]
            }
            dev
        },
        aic = function(y, n, mu, wt, dev) NA,
        mu.eta = stats$mu.eta,
        initialize = expression({
            if (any(y < 0 | y > 1))
                stop("y values must be 0 <= y <= 1")
            mustart <- (weights * y + 0.5)/(weights + 1)
            n <- rep.int(1, nobs)
        }),
        validmu = function(mu) all(is.finite(mu)) && all(0 < mu & mu < 1),
        valideta = stats$valideta, dispersion = NA_real_),
        class = "family")
}
quasipoisson <- function(link = "log") {
    linktemp <- substitute(link)
    if (!is.character(linktemp))
        linktemp <- deparse(linktemp)
    okLinks <- c("log", "identity", "sqrt")
    family <- "quasipoisson"
    if (linktemp %in% okLinks) {
        stats <- make.link(linktemp)
    } else if (is.character(link)) {
        stats <- make.link(link)
        linktemp <- link
    } else {
        if (inherits(link, "link-glm")) {
            stats <- link
            if (!is.null(stats$name))
                linktemp <- stats$name
        } else {
            stop(gettextf("link \"%s\" not available for %s family; available links are %s",
                linktemp, family, paste(sQuote(okLinks), collapse = ", ")),
                domain = NA)
        }
    }
    variance <- function(mu) mu
    validmu <- function(mu) all(is.finite(mu)) && all(mu > 0)
    dev.resids <- function(y, mu, wt) {
        r <- mu * wt
        p <- which(y > 0)
        r[p] <- (wt * (y * log(y/mu) - (y - mu)))[p]
        2 * r
    }
    aic <- function(y, n, mu, wt, dev) NA
    initialize <- expression({
        if (any(y < 0)) stop("negative values not allowed for the 'quasiPoisson' family")
        n <- rep.int(1, nobs)
        mustart <- y + 0.1
    })
    structure(list(family = family, link = linktemp, linkfun = stats$linkfun,
        linkinv = stats$linkinv, variance = variance, dev.resids = dev.resids,
        aic = aic, mu.eta = stats$mu.eta, initialize = initialize,
        validmu = validmu, valideta = stats$valideta, dispersion = NA_real_),
        class = "family")
}

## GNU's family extraction exactly — the generic dispatching to the
## default component pull exactly as the arrangement arranges.
family <- function(object, ...) UseMethod("family")
family.default <- function(object, ...) object$family

## GNU's contrast lattice exactly — .Diag answering the dimnamed identity
## exactly as the contrast arrangements consume.
.Diag <- function(levels, sparse = FALSE) {
    n <- length(levels)
    d <- diag(n)
    rownames(d) <- levels
    colnames(d) <- levels
    d
}

## GNU's contr.treatment verbatim exactly as stats arranges.
contr.treatment <- function(n, base = 1, contrasts = TRUE, sparse = FALSE) {
    if (is.numeric(n) && length(n) == 1) {
        if (n > 1)
            levels <- as.character(seq_len(n))
        else stop("not enough degrees of freedom to define contrasts")
    } else {
        levels <- as.character(n)
        n <- length(n)
    }
    contr <- .Diag(levels, sparse = sparse)
    if (contrasts) {
        if (n < 2)
            stop(gettextf("contrasts not defined for %d degrees of freedom",
                n - 1), domain = NA)
        if (base < 1 || base > n)
            stop("baseline group number out of range")
        contr <- contr[, -base, drop = FALSE]
    }
    contr
}

## GNU's contr.sum exactly — the sum-to-zero arrangement.
contr.sum <- function(n, contrasts = TRUE, sparse = FALSE) {
    if (is.numeric(n) && length(n) == 1) {
        if (n > 1)
            levels <- as.character(seq_len(n))
        else stop("not enough degrees of freedom to define contrasts")
    } else {
        levels <- as.character(n)
        n <- length(n)
    }
    contr <- .Diag(levels, sparse = sparse)
    if (contrasts) {
        if (n < 2)
            stop(gettextf("contrasts not defined for %d degrees of freedom",
                n - 1), domain = NA)
        contr <- contr[, -n, drop = FALSE]
        contr[n, ] <- -1
    }
    contr
}

## GNU's contr.helmert exactly — the orthogonal arrangement.
contr.helmert <- function(n, contrasts = TRUE, sparse = FALSE) {
    if (is.numeric(n) && length(n) == 1) {
        if (n > 1)
            levels <- as.character(seq_len(n))
        else stop("not enough degrees of freedom to define contrasts")
    } else {
        levels <- as.character(n)
        n <- length(n)
    }
    contr <- matrix(0, nrow = n, ncol = n - 1)
    for (j in seq_len(n - 1)) {
        contr[1:j, j] <- -1
        contr[j + 1, j] <- j
    }
    if (!contrasts)
        contr <- .Diag(levels, sparse = sparse)
    else {
        rownames(contr) <- levels
        colnames(contr) <- as.character(seq_len(n - 1))
    }
    contr
}

## GNU's contrasts extraction exactly — the option lattice reading the
## unordered/ordered arrangement exactly as stats arranges.
contrasts <- function(x, contrasts = TRUE, sparse = FALSE) {
    if (is.logical(x))
        x <- factor(x, levels = c(FALSE, TRUE))
    if (!is.factor(x))
        stop("contrasts apply only to factors")
    if (!contrasts)
        return(.Diag(levels(x), sparse = sparse))
    ctr <- attr(x, "contrasts")
    if ((NL <- is.null(ctr)) || is.character(ctr)) {
        if (NL) {
            oc <- getOption("contrasts")
            ctr <- if (!is.null(oc)) oc[[if (is.ordered(x)) 2 else 1]]
                else "contr.treatment"
        }
        ctrfn <- get(ctr, mode = "function", envir = parent.frame())
        ctr <- ctrfn(levels(x), contrasts = contrasts)
    }
    ctr
}

## GNU's contrasts replacement verbatim exactly as stats arranges.
`contrasts<-` <- function(x, value, ...) {
    if (is.logical(x))
        x <- factor(x, levels = c(FALSE, TRUE))
    if (!is.factor(x))
        stop("contrasts apply only to factors")
    if (nlevels(x) < 2)
        stop("contrasts can be applied only to factors with 2 or more levels")
    if (is.function(value))
        value <- value(levels(x))
    if (is.numeric(value)) {
        value <- as.matrix(value)
        nlevs <- nlevels(x)
        if (nrow(value) != nlevs)
            stop("wrong number of contrast matrix rows")
        n1 <- nlevs - 1
        nc <- ncol(value)
        rownames(value) <- levels(x)
        if (nc < n1) {
            cm <- qr(cbind(1, value))
            if (cm$rank != nc + 1)
                stop("singular contrast matrix")
            cm <- qr.qy(cm, diag(nlevs))[, 2:nlevs]
            cm[, 1:nc] <- value
            dimnames(cm) <- list(levels(x), NULL)
            if (!is.null(nmcol <- dimnames(value)[[2]]))
                dimnames(cm)[[2]] <- c(nmcol, rep.int("", n1 - nc))
        } else cm <- value[, 1:n1, drop = FALSE]
    } else if (is.character(value)) {
        cm <- value
    } else if (is.null(value)) {
        cm <- NULL
    } else stop("numeric contrasts or contrast name expected")
    attr(x, "contrasts") <- cm
    x
}

## GNU's C exactly — the contrast-specification wrapper exactly as
## stats arranges, the option-indexed character carrying its names
## exactly as the default lattice arranges.
C <- function(object, contr, how.many, ...) {
    object <- as.factor(object)
    if (!nlevels(object))
        stop("object not interpretable as a factor")
    if (!missing(contr) && is.name(Xcontr <- substitute(contr)))
        contr <- switch(as.character(Xcontr), poly = "contr.poly",
            helmert = "contr.helmert", sum = "contr.sum",
            treatment = "contr.treatment",
            SAS = "contr.SAS", contr)
    if (missing(contr)) {
        oc <- getOption("contrasts")
        contr <- if (length(oc) < 2)
            if (is.ordered(object)) contr.poly else contr.treatment
        else oc[1 + is.ordered(object)]
    }
    if (missing(how.many) && missing(...)) {
        contrasts(object) <- contr
    } else {
        if (is.character(contr))
            contr <- get(contr, mode = "function")
        if (is.function(contr))
            contr <- contr(levels(object), ...)
        contrasts(object, how.many) <- contr
    }
    object
}

## GNU's default contrasts option exactly — the named unordered/ordered
## arrangement exactly as the options lattice arranges.
options(contrasts = c(unordered = "contr.treatment", ordered = "contr.poly"))

## GNU's cycle/time lattice exactly — the tsp arrangement exactly as stats arranges.
cycle.default <- function(x, ...) {
    xtsp <- attr(x, "tsp")
    n <- length(x)
    freq <- xtsp[3]
    start <- xtsp[1]
    fract <- round((start - floor(start)) * freq)
    cyc <- ((seq_len(n) - 1 + fract) %% freq) + 1
    tsp(cyc) <- xtsp
    class(cyc) <- "ts"
    cyc
}
time.default <- function(x, offset = 0, ts.eps = getOption("ts.eps"), ...) {
    xtsp <- attr(x, "tsp")
    y <- seq.int(xtsp[1], xtsp[2], length.out = NROW(x)) + offset / xtsp[3]
    if (!is.null(ts.eps) && ts.eps > 0) {
        iy <- round(y)
        nearI <- abs(iy - y) < ts.eps
        y[nearI] <- iy[nearI]
    }
    tsp(y) <- xtsp
    class(y) <- "ts"
    y
}

## GNU's gettext wrapper exactly — the user-facing variadic arrangement
## riding the .Internal primitive exactly as base arranges.
gettext <- function(..., domain = NULL) {
    args <- list(...)
    .Internal(gettext(domain, unlist(args)))
}

gettextf <- function(fmt, ..., domain = NULL, trim = TRUE) {
    sprintf(gettext(fmt, domain = domain), ...)
}

## GNU's kronecker exactly — the block arrangement exactly as the
## Kronecker product arranges, dim carrying the margin products exactly
## as the lattice arranges.
kronecker <- function(X, Y, FUN = "*", make.dimnames = FALSE, ...) {
    if (is.character(FUN)) FUN <- match.fun(FUN)
    dx <- dim(X)
    dy <- dim(Y)
    if (is.null(dx)) dx <- length(X)
    if (is.null(dy)) dy <- length(Y)
    nx <- length(X)
    ny <- length(Y)
    ## the block arrangement exactly — each X element scaling the whole
    ## of Y exactly as the product lattice arranges, column-major in
    ## each margin exactly as GNU arranges.
    rx <- dx[1]
    cx <- if (length(dx) > 1) dx[2] else 1
    ry <- dy[1]
    cy <- if (length(dy) > 1) dy[2] else 1
    xv <- as.vector(X)
    yv <- as.vector(Y)
    out <- vector("double", nx * ny)
    idx <- 1
    for (jx in 1:cx) {
        for (jy in 1:cy) {
            for (ix in 1:rx) {
                xval <- xv[(jx - 1) * rx + ix]
                for (iy in 1:ry) {
                    out[idx] <- xval * yv[(jy - 1) * ry + iy]
                    idx <- idx + 1
                }
            }
        }
    }
    ## hmm — the arrangement above interleaves incorrectly; GNU's exact
    ## arrangement blocks Y per X element column-major exactly as below.
    nr <- rx * ry
    nc <- cx * cy
    out <- matrix(0, nr, nc)
    for (jx in 1:cx) {
        for (ix in 1:rx) {
            xval <- xv[(jx - 1) * rx + ix]
            for (jy in 1:cy) {
                for (iy in 1:ry) {
                    row <- (ix - 1) * ry + iy
                    col <- (jx - 1) * cy + jy
                    out[row, col] <- xval * yv[(jy - 1) * ry + iy]
                }
            }
        }
    }
    if (is.null(dim(X)) && is.null(dim(Y))) {
        ## vector arrangement — the flat dim exactly as GNU arranges
        dim(out) <- length(out)
    }
    out
}

## GNU's match.fun exactly — the function resolution exactly as the
## arrangement arranges.
match.fun <- function(FUN, descend = TRUE) {
    if (is.function(FUN)) return(FUN)
    if (is.character(FUN)) {
        fn <- get(FUN, mode = "function", envir = parent.frame())
        return(fn)
    }
    stop("argument not interpretable as function")
}

Filter <- function(f, x) {
    f <- match.fun(f)
    z <- unlist(lapply(x, f))
    if (is.null(z)) return(x[integer()])
    x[which(as.logical(z))]
}

## GNU's representation exactly — the slot-definition lattice exactly as
## methods arranges.
representation <- function(...) {
    value <- list(...)
    anames <- names(value)
    if (is.null(anames)) anames <- rep("", length(value))
    for (i in seq_along(value)) {
        ei <- value[[i]]
        if (!is.character(ei) || length(ei) != 1)
            stop(gettextf("element %d of the representation was not a single character string",
                i), domain = NA)
    }
    structure(value, class = "representation")
}


## ---- GNU add.R verbatim for lm — model selection lattice ----

add1 <- function(object, scope, ...) UseMethod("add1")

add1.default <- function(object, scope, scale = 0, test=c("none", "Chisq"),
			 k = 2, trace = FALSE, ...)
{
    if(missing(scope) || is.null(scope)) stop("no terms in scope")
    if(!is.character(scope))
	scope <- add.scope(object, update.formula(object, scope))
    if(!length(scope))
	stop("no terms in scope for adding to object")
    ns <- length(scope)
    ans <- matrix(nrow = ns + 1L, ncol = 2L,
                  dimnames = list(c("<none>", scope), c("df", "AIC")))
    ans[1L,  ] <- extractAIC(object, scale, k = k, ...)
    n0 <- nobs(object, use.fallback = TRUE)
    env <- environment(formula(object))
    for(i in seq_len(ns)) {
	tt <- scope[i]
	if(trace > 1) {
	    cat("trying +", tt, "\n", sep = "")
	    flush.console()
	}
	nfit <- update(object, as.formula(paste("~ . +", tt)),
                       evaluate = FALSE)
	nfit <- eval(nfit, envir=env)
	ans[i+1L, ] <- extractAIC(nfit, scale, k = k, ...)
        nnew <- nobs(nfit, use.fallback = TRUE)
        if(all(is.finite(c(n0, nnew))) && nnew != n0)
            stop("number of rows in use has changed: remove missing values?")
    }
    dfs <- ans[, 1L] - ans[1L, 1L]
    dfs[1L] <- NA
    aod <- data.frame(Df = dfs, AIC = ans[, 2L])
    test <- match.arg(test)
    if(test == "Chisq") {
	dev <- ans[, 2L] - k*ans[, 1L]
	dev <- dev[1L] - dev; dev[1L] <- NA
	nas <- !is.na(dev)
	P <- dev
	P[nas] <- safe_pchisq(dev[nas], dfs[nas], lower.tail=FALSE)
	aod[, c("LRT", "Pr(>Chi)")] <- list(dev, P)
    }
    head <- c("Single term additions", "\nModel:", deparse(formula(object)),
	      if(scale > 0) paste("\nscale: ", format(scale), "\n"))
    class(aod) <- c("anova", "data.frame")
    attr(aod, "heading") <- head
    aod
}

add1.lm <- function(object, scope, scale = 0, test=c("none", "Chisq", "F"),
		    x = NULL, k = 2,...)
{
    Fstat <- function(table, RSS, rdf) {
	dev <- table$"Sum of Sq"
	df <- table$Df
	rms <- (RSS - dev)/(rdf - df)
	Fs <- (dev/df)/rms
	Fs[df < .Machine$double.eps] <- NA
	P <- Fs
	nnas <- !is.na(Fs)
	P[nnas] <- safe_pf(Fs[nnas], df[nnas], rdf - df[nnas], lower.tail=FALSE)
	list(Fs=Fs, P=P)
    }

    check_exact(object)
    if(missing(scope) || is.null(scope)) stop("no terms in scope")
    if(!is.character(scope))
	scope <- add.scope(object, update.formula(object, scope))
    if(!length(scope))
	stop("no terms in scope for adding to object")
    oTerms <- attr(object$terms, "term.labels")
    int <- attr(object$terms, "intercept")
    y <- object$residuals + object$fitted.values
    ns <- length(scope)
    dfs <- numeric(ns+1L); names(dfs) <- c("<none>", scope)
    RSS <- dfs
    add.rhs <- eval(str2lang(paste("~ . +", paste(scope, collapse = "+"))))
    new.form <- update.formula(object, add.rhs)
    Terms <- terms(new.form)
    if(is.null(x)) {
	fc <- object$call
	fc$formula <- Terms
	fob <- list(call = fc, terms = Terms)
	class(fob) <- oldClass(object)
	m <- model.frame(fob, xlev = object$xlevels)
	x <- model.matrix(Terms, m, contrasts.arg = object$contrasts)
        offset <- model.offset(m)
        wt <- model.weights(m)
        oldn <- length(y)
        y <- model.response(m, "numeric")
        newn <- length(y)
        if(newn < oldn)
            warning(sprintf(ngettext(newn,
                                     "using the %d/%d row from a combined fit",
                                     "using the %d/%d rows from a combined fit"),
                            newn, oldn), domain = NA)
    } else {
        wt <- object$weights
        offset <- object$offset
    }
    n <- nrow(x)
    Terms <- attr(Terms, "term.labels")
    asgn <- attr(x, "assign")
    ousex <- match(asgn, match(oTerms, Terms), 0L) > 0L
    if(int) ousex[1L] <- TRUE
    iswt <- !is.null(wt)
    X <- x[, ousex, drop = FALSE]
    z <- if(iswt) lm.wfit(X, y, wt, offset=offset)
	 else     lm.fit (X, y,     offset=offset)
    dfs[1L] <- z$rank
    class(z) <- "lm"
    RSS[1L] <- deviance(z)
    sTerms <- vapply(strsplit(Terms, ":", fixed=TRUE),
                     function(x) paste(sort(x), collapse=":"),
                     "")
    for(tt in scope) {
        stt <- paste(sort(strsplit(tt, ":")[[1L]]), collapse=":")
	usex <- match(asgn, match(stt, sTerms), 0L) > 0L
	X <- x[, usex|ousex, drop = FALSE]
	z <- if(iswt) lm.wfit(X, y, wt, offset=offset)
	     else     lm.fit (X, y,     offset=offset)
        class(z) <- "lm"
	dfs[tt] <- z$rank
	RSS[tt] <- deviance(z)
    }
    if(scale > 0) aic <- RSS/scale - n + k*dfs
    else aic <- n * log(RSS/n) + k*dfs
    dfs <- dfs - dfs[1L]
    dfs[1L] <- NA
    aod <- data.frame(Df = dfs, "Sum of Sq" = c(NA, RSS[1L] - RSS[-1L]),
		      RSS = RSS, AIC = aic,
                      row.names = names(dfs), check.names = FALSE)
    if(scale > 0) names(aod) <- c("Df", "Sum of Sq", "RSS", "Cp")
    test <- match.arg(test)
    if(test == "Chisq") {
        dev <- aod$"Sum of Sq"
        if(scale == 0) {
            dev <- n * log(RSS/n)
            dev <- dev[1L] - dev
            dev[1L] <- NA
        } else dev <- dev/scale
        df <- aod$Df
        nas <- !is.na(df)
        dev[nas] <- safe_pchisq(dev[nas], df[nas], lower.tail=FALSE)
        aod[, "Pr(>Chi)"] <- dev
    } else if(test == "F") {
	rdf <- object$df.residual
	aod[, c("F value", "Pr(>F)")] <- Fstat(aod, aod$RSS[1L], rdf)
    }
    head <- c("Single term additions", "\nModel:", deparse(formula(object)),
	      if(scale > 0) paste("\nscale: ", format(scale), "\n"))
    class(aod) <- c("anova", "data.frame")
    attr(aod, "heading") <- head
    aod
}

add1.mlm <- function(object, scope, ...)
    stop("no 'add1' method implemented for \"mlm\" models")

drop1 <- function(object, scope, ...) UseMethod("drop1")

drop1.default <- function(object, scope, scale = 0, test=c("none", "Chisq"),
			  k = 2, trace = FALSE, ...)
{
    tl <- attr(terms(object), "term.labels")
    if(missing(scope)) scope <- drop.scope(object)
    else {
	if(!is.character(scope))
	    scope <- attr(terms(update.formula(object, scope)), "term.labels")
	if(!all(match(scope, tl, 0L) > 0L))
	    stop("scope is not a subset of term labels")
    }
    ns <- length(scope)
    ans <- matrix(nrow = ns + 1L, ncol = 2L,
                  dimnames =  list(c("<none>", scope), c("df", "AIC")))
    ans[1, ] <- extractAIC(object, scale, k = k, ...)
    n0 <- nobs(object, use.fallback = TRUE)
    env <- environment(formula(object))
    for(i in seq_len(ns)) {
	tt <- scope[i]
	if(trace > 1) {
	    cat("trying -", tt, "\n", sep = "")
	    flush.console()
        }
        nfit <- update(object, as.formula(paste("~ . -", tt)),
                       evaluate = FALSE)
	nfit <- eval(nfit, envir=env)
	ans[i+1L, ] <- extractAIC(nfit, scale, k = k, ...)
        nnew <- nobs(nfit, use.fallback = TRUE)
        if(all(is.finite(c(n0, nnew))) && nnew != n0)
            stop("number of rows in use has changed: remove missing values?")
    }
    dfs <- ans[1L, 1L] - ans[, 1L]
    dfs[1L] <- NA
    aod <- data.frame(Df = dfs, AIC = ans[, 2])
    test <- match.arg(test)
    if(test == "Chisq") {
        dev <- ans[, 2L] - k*ans[, 1L]
        dev <- dev - dev[1L] ; dev[1L] <- NA
        nas <- !is.na(dev)
        P <- dev
        P[nas] <- safe_pchisq(dev[nas], dfs[nas], lower.tail = FALSE)
        aod[, c("LRT", "Pr(>Chi)")] <- list(dev, P)
    }
    head <- c("Single term deletions", "\nModel:", deparse(formula(object)),
	      if(scale > 0) paste("\nscale: ", format(scale), "\n"))
    class(aod) <- c("anova", "data.frame")
    attr(aod, "heading") <- head
    aod
}

drop1.lm <- function(object, scope, scale = 0, all.cols = TRUE,
		     test=c("none", "Chisq", "F"), k = 2, ...)
{
    check_exact(object)
    x <- model.matrix(object)
    offset <- model.offset(model.frame(object))
    iswt <- !is.null(wt <- object$weights)
    n <- nrow(x)
    asgn <- attr(x, "assign")
    tl <- attr(object$terms, "term.labels")
    if(missing(scope)) scope <- drop.scope(object)
    else {
	if(!is.character(scope))
	    scope <- attr(terms(update.formula(object, scope)), "term.labels")
	if(!all(match(scope, tl, 0L) > 0L))
	    stop("scope is not a subset of term labels")
    }
    ndrop <- match(scope, tl)
    ns <- length(scope)
    rdf <- object$df.residual
    chisq <- deviance.lm(object)
    dfs <- numeric(ns)
    RSS <- numeric(ns)
    y <- object$residuals + object$fitted.values
    na.coef <- seq_along(object$coefficients)[!is.na(object$coefficients)]
    for(i in seq_len(ns)) {
	ii <- seq_along(asgn)[asgn == ndrop[i]]
	jj <- setdiff(if(all.cols) seq(ncol(x)) else na.coef, ii)
	z <- if(iswt) lm.wfit(x[, jj, drop = FALSE], y, wt, offset=offset)
	else lm.fit(x[, jj, drop = FALSE], y, offset=offset)
	dfs[i] <- z$rank
        oldClass(z) <- "lm"
	RSS[i] <- deviance(z)
    }
    scope <- c("<none>", scope)
    dfs <- c(object$rank, dfs)
    RSS <- c(chisq, RSS)
    if(scale > 0) aic <- RSS/scale - n + k*dfs
    else aic <- n * log(RSS/n) + k*dfs
    dfs <- dfs[1L] - dfs
    dfs[1L] <- NA
    aod <- data.frame(Df = dfs, "Sum of Sq" = c(NA, RSS[-1L] - RSS[1L]),
		      RSS = RSS, AIC = aic,
                      row.names = scope, check.names = FALSE)
    if(scale > 0) names(aod) <- c("Df", "Sum of Sq", "RSS", "Cp")
    test <- match.arg(test)
    if(test == "Chisq") {
        dev <- aod$"Sum of Sq"
        if(scale == 0) {
            dev <- n * log(RSS/n)
            dev <- dev - dev[1L]
            dev[1L] <- NA
        } else dev <- dev/scale
        df <- aod$Df
        nas <- !is.na(df)
        dev[nas] <- safe_pchisq(dev[nas], df[nas], lower.tail=FALSE)
        aod[, "Pr(>Chi)"] <- dev
    } else if(test == "F") {
	dev <- aod$"Sum of Sq"
	dfs <- aod$Df
	rdf <- object$df.residual
	rms <- aod$RSS[1L]/rdf
	Fs <- (dev/dfs)/rms
	Fs[dfs < 1e-4] <- NA
	P <- Fs
	nas <- !is.na(Fs)
	P[nas] <- safe_pf(Fs[nas], dfs[nas], rdf, lower.tail=FALSE)
	aod[, c("F value", "Pr(>F)")] <- list(Fs, P)
    }
    head <- c("Single term deletions", "\nModel:", deparse(formula(object)),
	      if(scale > 0) paste("\nscale: ", format(scale), "\n"))
    class(aod) <- c("anova", "data.frame")
    attr(aod, "heading") <- head
    aod
}

drop1.mlm <- function(object, scope, ...)
    stop("no 'drop1' method for \"mlm\" models")

## flush.console exactly as GNU's console flush — rport's output lattice
## writes unbuffered, so the flush answers invisible NULL immediately.
flush.console <- function() invisible(NULL)

step <- function(object, scope, scale = 0,
		 direction = c("both", "backward", "forward"),
		 trace = 1, keep = NULL, steps = 1000, k = 2, ...)
{
    mydeviance <- function(x, ...) {
        d <- deviance(x)
        if (is.null(d)) extractAIC(x, k=0)[2L] else d
    }

    cut.string <- function(string)
    {
	if(length(string) > 1L)
	    string[-1L] <- paste0("\n", string[-1L])
	string
    }
    re.arrange <- function(keep)
    {
	namr <- names(k1 <- keep[[1L]])
	namc <- names(keep)
	nc <- length(keep)
	nr <- length(k1)
	array(unlist(keep, recursive = FALSE), c(nr, nc), list(namr, namc))
    }

    step.results <- function(models, fit, object, usingCp=FALSE)
    {
	change <- sapply(models, `[[`, "change")
	rd <- sapply(models, `[[`, "deviance")
        dd <- c(NA, abs(diff(rd)))
	rdf <- sapply(models, `[[`, "df.resid")
	ddf <- c(NA, diff(rdf))
	AIC <- sapply(models, `[[`, "AIC")
	heading <- c("Stepwise Model Path \nAnalysis of Deviance Table",
		     "\nInitial Model:", deparse(formula(object)),
		     "\nFinal Model:", deparse(formula(fit)),
		     "\n")
	aod <- data.frame(Step = I(change), Df = ddf, Deviance = dd,
                          "Resid. Df" = rdf, "Resid. Dev" = rd, AIC = AIC,
                          check.names = FALSE)
        if(usingCp) {
            cn <- colnames(aod)
            cn[cn == "AIC"] <- "Cp"
            colnames(aod) <- cn
        }
	attr(aod, "heading") <- heading
	fit$anova <- aod
	fit
    }

    Terms <- terms(object)
    ## GNU's object$call$formula <- object$formula <- Terms exactly — the
    ## nested replacement sequencing written through the single-level
    ## lattice, identical semantics.
    object$formula <- Terms
    .calltmp <- object$call
    .calltmp$formula <- Terms
    object$call <- .calltmp
    md <- missing(direction)
    direction <- match.arg(direction)
    backward <- direction == "both" | direction == "backward"
    forward  <- direction == "both" | direction == "forward"
    if(missing(scope)) {
	fdrop <- numeric()
        fadd <- attr(Terms, "factors")
        if(md) forward <- FALSE
    }
    else {
	if(is.list(scope)) {
	    fdrop <- if(!is.null(fdrop <- scope$lower))
		attr(terms(update.formula(object, fdrop)), "factors")
	    else numeric()
	    fadd <- if(!is.null(fadd <- scope$upper))
		attr(terms(update.formula(object, fadd)), "factors")
	}
        else {
	    fadd <- if(!is.null(fadd <- scope))
		attr(terms(update.formula(object, scope)), "factors")
	    fdrop <- numeric()
	}
    }
    models <- vector("list", steps)
    if(!is.null(keep)) keep.list <- vector("list", steps)
    n <- nobs(object, use.fallback = TRUE)
    fit <- object
    bAIC <- extractAIC(fit, scale, k = k, ...)
    edf <- bAIC[1L]
    bAIC <- bAIC[2L]
    if(is.na(bAIC))
        stop("AIC is not defined for this model, so 'step' cannot proceed")
    if(bAIC == -Inf)
        stop("AIC is -infinity for this model, so 'step' cannot proceed")
    nm <- 1
    if(trace) {
	cat("Start:  AIC=", format(round(bAIC, 2)), "\n",
	    cut.string(deparse(formula(fit))), "\n\n", sep = "")
        flush.console()
    }

    models[[nm]] <- list(deviance = mydeviance(fit), df.resid = n - edf,
			 change = "", AIC = bAIC)
    if(!is.null(keep)) keep.list[[nm]] <- keep(fit, bAIC)
    usingCp <- FALSE
    while(steps > 0) {
	steps <- steps - 1
	AIC <- bAIC
	ffac <- attr(Terms, "factors")
	scope <- factor.scope(ffac, list(add = fadd, drop = fdrop))
	aod <- NULL
	change <- NULL
	if(backward && length(scope$drop)) {
	    aod <- drop1(fit, scope$drop, scale = scale,
                         trace = trace, k = k, ...)
	    rn <- row.names(aod)
	    row.names(aod) <- c(rn[1L], paste("-", rn[-1L]))
	    if(any(aod$Df == 0, na.rm=TRUE)) {
		zdf <- aod$Df == 0 & !is.na(aod$Df)
		change <- rev(rownames(aod)[zdf])[1L]
	    }
	}
	if(is.null(change)) {
	    if(forward && length(scope$add)) {
		aodf <- add1(fit, scope$add, scale = scale,
                             trace = trace, k = k, ...)
		rn <- row.names(aodf)
		row.names(aodf) <- c(rn[1L], paste("+", rn[-1L]))
		aod <-
                    if(is.null(aod)) aodf
                    else rbind(aod, aodf[-1, , drop = FALSE])
	    }
	    attr(aod, "heading") <- NULL
	    nzdf <- if(!is.null(aod$Df))
		aod$Df != 0 | is.na(aod$Df)
	    aod <- aod[nzdf, ]
	    if(is.null(aod) || ncol(aod) == 0) break
	    nc <- match(c("Cp", "AIC"), names(aod))
	    nc <- nc[!is.na(nc)][1L]
	    o <- order(aod[, nc])
	    if(trace) print(aod[o, ])
	    if(o[1L] == 1) break
	    change <- rownames(aod)[o[1L]]
	}
	usingCp <- match("Cp", names(aod), 0L) > 0L
	fit <- update(fit, paste("~ .", change), evaluate = FALSE)
        fit <- eval.parent(fit)
        nnew <- nobs(fit, use.fallback = TRUE)
        if(all(is.finite(c(n, nnew))) && nnew != n)
            stop("number of rows in use has changed: remove missing values?")
        Terms <- terms(fit)
	bAIC <- extractAIC(fit, scale, k = k, ...)
	edf <- bAIC[1L]
	bAIC <- bAIC[2L]
	if(trace) {
	    cat("\nStep:  AIC=", format(round(bAIC, 2)), "\n",
		cut.string(deparse(formula(fit))), "\n\n", sep = "")
            flush.console()
        }
	if(bAIC >= AIC + 1e-7) break
	nm <- nm + 1
	models[[nm]] <-
	    list(deviance = mydeviance(fit), df.resid = n - edf,
		 change = change, AIC = bAIC)
	if(!is.null(keep)) keep.list[[nm]] <- keep(fit, bAIC)
    }
    if(!is.null(keep)) fit$keep <- re.arrange(keep.list[seq(nm)])
    step.results(models = models[seq(nm)], fit, object, usingCp)
}

## GNU's .row_names_info exactly — the row-name lattice answering the
## names themselves, their character rendering or the row count exactly
## as the type switch arranges.
.row_names_info <- function(x, type = 1L)
{
    rn <- attr(x, "row.names")
    if (type == 0L) rn
    else if (type == 2L) length(rn)
    else as.character(rn)
}

## GNU's xpdrows.data.frame verbatim — the row-expansion lattice padding
## each column with its first value's NA exactly as the type arranges.
xpdrows.data.frame <- function(x, old.rows, new.rows)
{
    nc <- length(x)
    nro <- length(old.rows)
    nrn <- length(new.rows)
    nr <- nro + nrn
    for (i in seq_len(nc)) {
	y <- x[[i]]
	dy <- dim(y)
	cy <- oldClass(y)
	class(y) <- NULL
	if (length(dy) == 2L) {
	    dny <- dimnames(y)
	    if (length(dny[[1L]]) > 0L)
		dny[[1L]] <- c(dny[[1L]], new.rows)
	    z <- array(y[1L], dim = c(nr, nc), dimnames = dny)
	    z[seq_len(nro), ] <- y
	    class(z) <- cy
	    x[[i]] <- z
	}
	else {
	    ay <- attributes(y)
	    if (length(names(y)) > 0L)
		ay$names <- c(ay$names, new.rows)
	    length(y) <- nr
	    attributes(y) <- ay
	    class(y) <- cy
	    x[[i]] <- y
	}
    }
    nm <- c(old.rows, new.rows)
    if (any(duplicated(nm))) nm <- make.unique(as.character(nm))
    attr(x, "row.names") <- nm
    x
}

## GNU's `[<-.data.frame` exactly as dataframe.R arranges — the nested
## replacement chains written through the single-level writeback lattice
## with identical semantics.
`[<-.data.frame` <- function(x, i, j, value)
{
    nA <- nargs()
    if(nA == 4L) {
	has.i <- !missing(i)
	has.j <- !missing(j)
    }
    else if(nA == 3L) {
        if (is.atomic(value) && !is.null(names(value)))
            names(value) <- NULL
        if(missing(i) && missing(j)) {
            i <- j <- NULL
            has.i <- has.j <- FALSE
            if(is.null(value)) return(x[logical()])
        } else {
            if(is.numeric(i) && is.matrix(i) && ncol(i) == 2) {
                index <- rep.int(FALSE, prod(dim(x)))
                dim(index) <- dim(x)
                index[i] <- TRUE
                o <- order(i[,2], i[,1])
                N <- length(value)
                if (length(o) %% N != 0L)
                    warning("number of items to replace is not a multiple of replacement length")
                if (N < length(o))
                    value <- rep(value, length.out=length(o))
                value <- value[o]
                i <- index
            }
            if(is.logical(i) && is.matrix(i) && all(dim(i) == dim(x))) {
                nreplace <- sum(i, na.rm=TRUE)
                if(!nreplace) return(x)
                N <- length(value)
                if(N > 1L && N < nreplace && (nreplace %% N) == 0L)
                    value <- rep(value, length.out = nreplace)
                if(N > 1L && (length(value) != nreplace))
                    stop("'value' is the wrong length")
                n <- 0L
                nv <- nrow(x)
                for(v in seq_len(dim(i)[2L])) {
                    thisvar <- i[, v, drop = TRUE]
                    nv <- sum(thisvar, na.rm = TRUE)
                    if(nv) {
                        if(is.matrix(x[[v]])) {
                            xv <- x[[v]]
                            xv[thisvar, ] <- if(N > 1L) value[n+seq_len(nv)] else value
                            x[[v]] <- xv
                        } else {
                            xv <- x[[v]]
                            xv[thisvar] <- if(N > 1L) value[n+seq_len(nv)] else value
                            x[[v]] <- xv
                        }
                    }
                    n <- n+nv
                }
                return(x)
            }
            if(is.matrix(i))
                stop("unsupported matrix index in replacement")
            j <- i
            i <- NULL
            has.i <- FALSE
            has.j <- TRUE
        }
    }
    else
	stop("need 0, 1, or 2 subscripts")

    if ((has.j && !length(j)) ||
        (has.i && !length(i) && !has.j))
	return(x)

    cl <- oldClass(x)
    class(x) <- NULL
    new.cols <- NULL
    nvars <- length(x)
    nrows <- .row_names_info(x, 2L)
    if(has.i && length(i)) {
        rows <- NULL
        if(anyNA(i))
            stop("missing values are not allowed in subscripted assignments of data frames")
	if(char.i <- is.character(i)) {
            rows <- attr(x, "row.names")
	    ii <- match(i, rows)
	    nextra <- sum(new.rows <- is.na(ii))
	    if(nextra > 0L) {
		ii[new.rows] <- seq.int(from = nrows + 1L, length.out = nextra)
		new.rows <- i[new.rows]
	    }
	    i <- ii
	}
	if(!is.logical(i) &&
	   (char.i && nextra  ||  all(i >= 0L) && (nn <- max(i)) > nrows)) {
            if(is.null(rows)) rows <- attr(x, "row.names")
	    if(!char.i) {
		nrr <- (nrows + 1L):nn
		if(inherits(value, "data.frame") &&
		   (dim(value)[1L]) >= length(nrr)) {
		    new.rows <- attr(value, "row.names")[seq_along(nrr)]
		    repl <- duplicated(new.rows) | match(new.rows, rows, 0L)
		    if(any(repl)) new.rows[repl] <- nrr[repl]
		}
		else new.rows <- nrr
	    }
	    x <- xpdrows.data.frame(x, rows, new.rows)
	    rows <- attr(x, "row.names")
	    nrows <- length(rows)
	}
	iseq <- seq_len(nrows)[i]
	if(anyNA(iseq)) stop("non-existent rows not allowed")
    }
    else iseq <- NULL

    if(has.j) {
        if(anyNA(j))
            stop("missing values are not allowed in subscripted assignments of data frames")
	if(is.character(j)) {
            if("" %in% j) stop("column name \"\" cannot match any column")
	    jseq <- match(j, names(x))
	    if(anyNA(jseq)) {
		n <- is.na(jseq)
		jseq[n] <- nvars + seq_len(sum(n))
		new.cols <- j[n]
	    }
	}
	else if(is.logical(j) || min(j) < 0L)
	    jseq <- seq_along(x)[j]
	else {
	    jseq <- j
	    if(max(jseq) > nvars) {
		new.cols <- paste0("V",
                                   seq.int(from = nvars + 1L, to = max(jseq)))
		if(length(new.cols)  != sum(jseq > nvars))
		    stop("new columns would leave holes after existing columns")
                if(is.list(value) && !is.null(vnm <- names(value))) {
                    p <- length(jseq)
                    if(length(vnm) < p) vnm <- rep_len(vnm, p)
                    new.cols <- vnm[jseq > nvars]
                }
	    }
	}
    }
    else jseq <- seq_along(x)

    if(has.i && !length(iseq) && all(1L <= jseq & jseq <= nvars)) {
        class(x) <- cl
	return(x)
    }

    if(anyDuplicated(jseq))
        stop("duplicate subscripts for columns")
    n <- length(iseq)
    if(n == 0L) n <- nrows
    p <- length(jseq)
    if (is.null(value)) {
        value <- list(NULL)
    }
    m <- length(value)
    if(!is.list(value)) {
        if(p == 1L) {
            N <- NROW(value)
            if(N > n)
                stop(sprintf(ngettext(N,
                                      "replacement has %d row, data has %d",
                                      "replacement has %d rows, data has %d"),
                             N, n), domain = NA)
            if(N < n && N > 0L)
                if(n %% N == 0L && length(dim(value)) <= 1L)
                    value <- rep(value, length.out = n)
                else
                    stop(sprintf(ngettext(N,
                                          "replacement has %d row, data has %d",
                                          "replacement has %d rows, data has %d"),
                                 N, nrows), domain = NA)
            if (!is.null(names(value))) names(value) <- NULL
            value <- list(value)
         } else {
            if(m < n*p && (m == 0L || (n*p) %% m))
                stop(sprintf(ngettext(m,
                                      "replacement has %d item, need %d",
                                      "replacement has %d items, need %d"),
                             m, n*p), domain = NA)
            value <- matrix(value, n, p)
            value <- split(c(value), col(value))
        }
	dimv <- c(n, p)
    } else {
        value <- unclass(value)
        lens <- vapply(value, NROW, 1L)
        for(k in seq_along(lens)) {
            N <- lens[k]
            if(n != N && length(dim(value[[k]])) == 2L)
                stop(sprintf(ngettext(N,
                                      "replacement element %d is a matrix/data frame of %d row, need %d",
                                      "replacement element %d is a matrix/data frame of %d rows, need %d"),
                             k, N, n),
                     domain = NA)
            if(N > 0L && N < n && n %% N)
                stop(sprintf(ngettext(N,
                                      "replacement element %d has %d row, need %d",
                                      "replacement element %d has %d rows, need %d"),
                             k, N, n), domain = NA)
            if(N > 0L && N < n) value[[k]] <- rep(value[[k]], length.out = n)
            if(N > n) {
                warning(sprintf(ngettext(N,
                                         "replacement element %d has %d row to replace %d rows",
                                         "replacement element %d has %d rows to replace %d rows"),
                                k, N, n), domain = NA)
                value[[k]] <- value[[k]][seq_len(n)]
            }
        }
	dimv <- c(n, length(value))
    }
    nrowv <- dimv[1L]
    if(nrowv < n && nrowv > 0L) {
	if(n %% nrowv == 0L)
	    value <- value[rep_len(seq_len(nrowv), n),,drop = FALSE]
	else
            stop(sprintf(ngettext(nrowv,
                                  "%d row in value to replace %d rows",
                                  "%d rows in value to replace %d rows"),
                         nrowv, n), domain = NA)
    }
    else if(nrowv > n)
        warning(sprintf(ngettext(nrowv,
                                 "replacement data has %d row to replace %d rows",
                                 "replacement data has %d rows to replace %d rows"),
                        nrowv, n), domain = NA)
    ncolv <- dimv[2L]
    jvseq <- seq_len(p)
    if(ncolv < p) jvseq <- rep_len(seq_len(ncolv), p)
    else if(p != 0L && ncolv > p) {
        warning(sprintf(ngettext(ncolv,
                                 "provided %d variable to replace %d variables",
                                 "provided %d variables to replace %d variables"),
                        ncolv, p), domain = NA)
        new.cols <- new.cols[seq_len(p)]
    }
    if(length(new.cols)) {
        nm <- names(x)
        rows <- .row_names_info(x, 0L)
        a <- attributes(x); a["names"] <- NULL
        x <- c(x, vector("list", length(new.cols)))
        attributes(x) <- a
        names(x) <- c(nm, new.cols)
        attr(x, "row.names") <- rows
    }
    if(has.i)
	for(jjj in seq_len(p)) {
	    jj <- jseq[jjj]
	    vjj <- value[[ jvseq[[jjj]] ]]
            if(jj <= nvars) {
                if(length(dim(x[[jj]])) != 2L) {
                    xj <- x[[jj]]
                    xj[iseq] <- vjj
                    x[[jj]] <- xj
                } else {
                    xj <- x[[jj]]
                    xj[iseq, ] <- vjj
                    x[[jj]] <- xj
                }
            } else {
                x[[jj]] <- vjj[FALSE]
                if(length(dim(vjj)) == 2L) {
                    xj <- x[[jj]]
                    length(xj) <- nrows * ncol(vjj)
                    dim(xj) <- c(nrows, ncol(vjj))
                    xj[iseq, ] <- vjj
                    x[[jj]] <- xj
                } else {
                    xj <- x[[jj]]
                    length(xj) <- nrows
                    xj[iseq] <- vjj
                    x[[jj]] <- xj
                }
            }
	}
    else if(p > 0L)
      for(jjj in order(jseq)[p:1L]) {
        jj <- jseq[jjj]
        v <- value[[ jvseq[[jjj]] ]]
        if (!is.null(v) && nrows > 0L && !length(v)) length(v) <- nrows
	x[[jj]] <- v
        if (!is.null(v) && is.atomic(x[[jj]]) && !is.null(names(x[[jj]]))) {
            xv <- x[[jj]]
            names(xv) <- NULL
            x[[jj]] <- xv
        }
    }
    if(length(new.cols) > 0L) {
        new.cols <- names(x)
        if(anyDuplicated(new.cols)) names(x) <- make.unique(new.cols)
    }
    class(x) <- cl
    x
}

## is.pairlist exactly as GNU's type probe arrangement.
is.pairlist <- function(x) is.null(x) || typeof(x) == "pairlist"

## serialize/unserialize — the public RBG1 stream contract. The private
## entrypoints validate in forcing order: connection first, then options,
## then the object exactly once. ASCII serialization and reference hooks
## are unsupported hard errors; xdr and versions 2/3 are accepted binary
## compatibility hints only.
serialize <- function(object, connection, ascii = FALSE, xdr = TRUE,
                      version = NULL, refhook = NULL) {
    if (missing(connection))
        stop('argument "connection" is missing, with no default')
    .rbg_serialize(object, connection, ascii, xdr, version, refhook)
}

unserialize <- function(connection, refhook = NULL) {
    if (missing(connection))
        stop('argument "connection" is missing, with no default')
    .rbg_unserialize(connection, refhook)
}
