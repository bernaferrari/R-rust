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

