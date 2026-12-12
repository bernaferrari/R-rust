## GNU verbatim closure layer from src/library/base/R/grep.R. The
## factor fast paths, coercion, and internal positional ordering live here.

grep <-
function(pattern, x, ignore.case = FALSE, perl = FALSE,
         value = FALSE, fixed = FALSE, useBytes = FALSE, invert = FALSE)
{
    pattern <- as.character(pattern)
    if(is.factor(x) && length(levx <- levels(x)) < length(x) &&
       !is.na(pattern[1L]))
    {
        value <- is.character(
            idxna <- suppressWarnings( # not repeat warning
                grep(pattern, NA_character_, ignore.case, perl,
                     value, fixed, useBytes, invert)))
        idx <- logical(length(levx))
        idx[grep(pattern, levx, ignore.case, perl, # value =
                 FALSE, fixed, useBytes, invert)] <- TRUE
        idx <- idx[x]
        if(length(idxna)) idx[is.na(x)] <- TRUE
        idx <- which(idx)
        if(value) {
            idx <- x[idx]
            structure(as.character(idx), names=names(idx))
        } else
            idx
    }
    else {
        ## when value = TRUE we return names
        if(!is.character(x)) x <- structure(as.character(x), names=names(x))
        .Internal(grep(pattern, x, ignore.case, value,
                       perl, fixed, useBytes, invert))
    }
}

grepl <-
function(pattern, x, ignore.case = FALSE, perl = FALSE,
         fixed = FALSE, useBytes = FALSE)
{
    if(is.factor(x) && length(levels(x)) < length(x)) {
        out <- grepl(pattern, c(levels(x), NA_character_),
                     ignore.case, perl, fixed, useBytes)
        outna <- out[length(out)]
        out <- out[x]
        out[is.na(x)] <- outna
        out
    } else {
        if(!is.character(x)) x <- as.character(x)
        .Internal(grepl(as.character(pattern), x, ignore.case, FALSE,
                        perl, fixed, useBytes, FALSE))
    }
}

sub <-
function(pattern, replacement, x, ignore.case = FALSE,
         perl = FALSE, fixed = FALSE, useBytes = FALSE)
{
    if(is.factor(x) && length(levels(x)) < length(x)) {
        sub(pattern, replacement, levels(x), ignore.case, perl, fixed, useBytes)[x]
    } else {
        if (!is.character(x)) x <- as.character(x)
        .Internal(sub(as.character(pattern), as.character(replacement), x,
                      ignore.case, perl, fixed, useBytes))
    }
}

gsub <-
function(pattern, replacement, x, ignore.case = FALSE,
         perl = FALSE, fixed = FALSE, useBytes = FALSE)
{
    if(is.factor(x) && length(levels(x)) < length(x)) {
        gsub(pattern, replacement, levels(x), ignore.case, perl, fixed, useBytes)[x]
    } else {
        if (!is.character(x)) x <- as.character(x)
        .Internal(gsub(as.character(pattern), as.character(replacement), x,
                       ignore.case, perl, fixed, useBytes))
    }
}

regexpr <-
function(pattern, text, ignore.case = FALSE, perl = FALSE,
         fixed = FALSE, useBytes = FALSE)
{
    if (is.factor(text) && length(levels(text)) < length(text)) {
        out <- regexpr(pattern, levels(text), ignore.case, perl, fixed, useBytes)
        structure(out[text],
            match.length   = attr(out, "match.length")[text],
            index.type     = attr(out, "index.type"),
            useBytes       = attr(out, "useBytes"),
            capture.start  = attr(out, "capture.start")[ text, , drop = FALSE],
            capture.length = attr(out, "capture.length")[text, , drop = FALSE],
            capture.names  = attr(out, "capture.names"))
    } else {
        if (!is.character(text)) text <- as.character(text)
        .Internal(regexpr(as.character(pattern), text,
                          ignore.case, perl, fixed, useBytes))
    }
}

gregexpr <-
function(pattern, text, ignore.case = FALSE, perl = FALSE,
         fixed = FALSE, useBytes = FALSE) {
    if (is.factor(text) && length(levels(text)) < length(text)) {
        out <- gregexpr(pattern, c(levels(text), NA_character_),
                        ignore.case, perl, fixed, useBytes)
        outna <- out[length(out)]
        out <- out[text]
        out[is.na(text)] <- outna
        out
    } else {
        if (!is.character(text)) text <- as.character(text)
        .Internal(gregexpr(as.character(pattern), text,
                           ignore.case, perl, fixed, useBytes))
    }
}

regexec <-
function(pattern, text, ignore.case = FALSE, perl = FALSE,
         fixed = FALSE, useBytes = FALSE)
{
    if (is.factor(text) && length(levels(text)) < length(text)) {
        out <- regexec(pattern, c(levels(text), NA_character_),
                       ignore.case, perl, fixed, useBytes)
        outna <- out[length(out)]
        out <- out[text]
        out[is.na(text)] <- outna
        return(out)
    }

    if (!is.character(text)) text <- as.character(text)
    if(!perl || fixed) {
        if(perl) warning(
              gettextf("argument '%s' will be ignored", "perl = TRUE"),
              domain = NA)
        return(.Internal(regexec(as.character(pattern), text, ignore.case, fixed,
                                 useBytes)))
    }

    ## For perl = TRUE, re-use regexpr(perl = TRUE) which always
    ## captures subexpressions.

    m <- regexpr(pattern, text,
                 ignore.case = ignore.case, useBytes = useBytes,
                 perl = TRUE)
    nm <- attr(m, 'capture.names')
    nm <- if(any(nzchar(nm))) c("", nm)
    match_data_from_pos_and_len <- function(pos, len, nm=NULL) {
        attr(pos, "match.length") <- len
        names(pos) <- nm
        pos
    }
    y <- vector("list", length(text))
    y[is.na(m)] <- list(match_data_from_pos_and_len(NA_integer_, NA_integer_))
    ind <- !is.na(m) & (m == -1L)
    if(any(ind)) {
        y[ind] <- list(match_data_from_pos_and_len(-1L, -1L))
    }
    ind <- !is.na(m) & !ind
    if(any(ind)) {
        pos <- cbind(m[ind],
                     attr(m, "capture.start")[ind, , drop = FALSE])
        len <- cbind(attr(m, "match.length")[ind],
                     attr(m, "capture.length")[ind, , drop = FALSE])
        y[ind] <- Map(match_data_from_pos_and_len,
                      split(pos, row(pos)),
                      split(len, row(len)),
                      list(nm))
    }
    if(identical(attr(m, "useBytes"), TRUE))
        y <- lapply(y, `attr<-`, "useBytes", TRUE)
    lapply(y, `attr<-`, "index.type", attr(m, "index.type"))
}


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

agrep <-
function(pattern, x, max.distance = 0.1, costs = NULL,
         ignore.case = FALSE, value = FALSE, fixed = TRUE,
         useBytes = FALSE)
{
    pattern <- as.character(pattern)
    if(!is.character(x)) x <- as.character(x)

    ## TRE needs integer costs: coerce here for simplicity.
    costs <- as.integer(.amatch_costs(costs))
    bounds <- .amatch_bounds(max.distance)

    .Internal(agrep(pattern, x, ignore.case, value, costs, bounds,
                    useBytes, fixed))
}

agrepl <-
function(pattern, x, max.distance = 0.1, costs = NULL,
         ignore.case = FALSE, fixed = TRUE, useBytes = FALSE)
{
    pattern <- as.character(pattern)
    if(!is.character(x)) x <- as.character(x)

    ## TRE needs integer costs: coerce here for simplicity.
    costs <- as.integer(.amatch_costs(costs))
    bounds <- .amatch_bounds(max.distance)

    .Internal(agrepl(pattern, x, ignore.case, FALSE, costs, bounds,
                     useBytes, fixed))
}

.amatch_bounds <-
function(x = 0.1)
{
    ## Expand max match distance argument for agrep() et al into bounds
    ## for the TRE regaparams struct.

    ## Note that TRE allows for possibly different (integer) costs for
    ## insertions, deletions and substitutions, and allows for specifying
    ## separate bounds for these numbers as well as the total number of
    ## "errors" (transformations) and the total cost.
    ##
    ## When using unit costs (and older versions of agrep() did not
    ## allow otherwise), the total number of errors is the same as the
    ## total cost, and bounds on the total number of errors imply the
    ## same bounds for the individual transformation counts.  This no
    ## longer holds when using possibly different costs.
    ##
    ## See ? agrep for details on handling the match distance argument.
    ##
    ## Older versions of agrep() expanded fractions (of the pattern
    ## length) in R code: but as the C code determines whether matching
    ## used bytes or characters, only the C code can determine the
    ## pattern length and hence expand fractions.
    ##
    ## Unspecified bounds are taken as NA_real_, and set to INT_MAX by
    ## the C code.

    if(!is.list(x)) {
        ## Sanity checks.
        if(!is.numeric(x) || (x < 0))
            stop("match distance components must be non-negative")
        bounds <- c(as.double(x), rep.int(NA_real_, 4L))
    } else {
        table <-
            c("cost", "insertions", "deletions", "substitutions", "all")
        ## Partial matching.
        pos <- pmatch(names(x), table)
        if(anyNA(pos)) {
            warning("unknown match distance components ignored")
            x <- x[!is.na(pos)]
        }
        names(x) <- table[pos]
        ## Sanity checks.
        x <- unlist(x)
        if(!all(is.numeric(x)) || any(x < 0))
            stop("match distance components must be non-negative")
        ## Defaults.
        if(!is.na(x["cost"])) {
            bounds <- rep.int(NA_real_, 5L)
        } else {
            ## If 'cost' is missing: if 'all' is missing it is set to
            ## 0.1, and the other transformation number bounds default
            ## to 'all'.
            if(is.na(x["all"]))
                x["all"] <- 0.1
            bounds <- c(NA_real_, rep.int(x["all"], 4L))
        }
        names(bounds) <- table
        bounds[names(x)] <- x
    }

    bounds
}

.amatch_costs <-
function(x = NULL)
{
    costs <- c(insertions = 1, deletions = 1, substitutions = 1)
    if(!is.null(x)) {
        x <- as.list(x)
        ## Partial matching.
        pos <- pmatch(names(x), names(costs))
        if(anyNA(pos)) {
            warning("unknown cost components ignored")
            x <- x[!is.na(pos)]
        }
        ## Sanity checks.
        x <- unlist(x)
        if(!all(is.numeric(x)) || any(x < 0))
            stop("cost components must be non-negative")
        costs[pos] <- x
    }

    costs
}
