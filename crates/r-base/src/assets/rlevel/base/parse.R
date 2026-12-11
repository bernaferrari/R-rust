## Wrap primitive parse exactly as GNU's R-level parse arranges, with the
## connection reading hoisted into the wrapper because rport's primitive
## consumes text rather than reading connection objects itself.
.parse_prim <- parse
parse <- function(file = "", n = NULL, text = NULL, prompt = "?",
                  keep.source = getOption("keep.source"), srcfile = NULL,
                  encoding = "unknown") {
    keep.source <- isTRUE(keep.source)
    if (!is.null(text)) {
        if (length(text) == 0L) return(expression())
        if (missing(srcfile)) {
            srcfile <- "<text>"
            if (keep.source)
                srcfile <- srcfilecopy(srcfile, text)
        }
        ## GNU passes the stdin connection here; rport's primitive consumes
        ## the text directly, which the text argument already arranges.
        return(.parse_prim(file = "", n = n, text = text, prompt = prompt,
                           keep.source = keep.source, srcfile = srcfile,
                           encoding = encoding))
    }
    if (is.character(file)) {
        if (file == "") {
            if (missing(srcfile))
                srcfile <- "<stdin>"
            return(.parse_prim(file = file, n = n, text = text, prompt = prompt,
                               keep.source = keep.source, srcfile = srcfile,
                               encoding = encoding))
        }
        filename <- file
        ## GNU opens the connection and reads within the internal parse;
        ## rport reads the lines here exactly as GNU's keep.source branch
        ## arranges, so the primitive always receives text.
        con <- file(filename, "r")
        lines <- readLines(con, warn = FALSE, encoding = encoding)
        close(con)
        if (!length(lines)) lines <- ""
        if (missing(srcfile)) {
            srcfile <- filename
            if (keep.source)
                srcfile <- srcfilecopy(filename, lines, file.mtime(filename),
                                       isFile = TRUE)
        }
        return(.parse_prim(file = "", n = n, text = lines, prompt = prompt,
                           keep.source = keep.source, srcfile = srcfile,
                           encoding = encoding))
    }
    if (inherits(file, "connection")) {
        n_target <- if (!is.null(n) && is.numeric(n) && length(n) == 1L && !is.na(n) && n >= 0) {
            as.integer(n)
        } else {
            -1L
        }
        if (n_target == 0L) return(expression())
        if (n_target > 0L) {
            buf <- character(0L)
            res <- expression()
            repeat {
                line <- readLines(file, n = 1L, warn = FALSE)
                if (length(line) == 0L) break
                buf <- c(buf, line)
                parsed <- tryCatch(
                    .parse_prim(file = "", n = n_target, text = buf, prompt = prompt,
                                keep.source = keep.source, srcfile = srcfile,
                                encoding = encoding),
                    error = function(e) e
                )
                if (!inherits(parsed, "error")) {
                    res <- parsed
                    if (length(res) >= n_target) {
                        # A semicolon may leave more expressions on this line.
                        # The parser locates the end even inside quoted text.
                        if (!grepl(";", line, fixed = TRUE)) break
                        located <- if (!is.null(attr(res, "srcref"))) res else
                            .parse_prim(file = "", n = n_target, text = buf, prompt = prompt,
                                        keep.source = TRUE, encoding = encoding)
                        last <- attr(located, "srcref")[[n_target]]
                        rest <- substring(line, last[6L] + 1L)
                        if (grepl("^[[:space:]]*;", rest)) {
                            rest <- sub("^[[:space:]]*;", "", rest)
                            if (nzchar(rest)) pushBack(rest, file)
                        }
                        break
                    }
                }
            }
            if (length(res) == 0L && length(buf) > 0L) {
                res <- .parse_prim(file = "", n = n_target, text = buf, prompt = prompt,
                                   keep.source = keep.source, srcfile = srcfile,
                                   encoding = encoding)
            }
            return(res)
        }
        lines <- readLines(file, warn = FALSE)
        return(.parse_prim(file = "", n = n, text = lines, prompt = prompt,
                           keep.source = keep.source, srcfile = srcfile,
                           encoding = encoding))
    }
    .parse_prim(file = file, n = n, text = text, prompt = prompt,
                keep.source = keep.source, srcfile = srcfile,
                encoding = encoding)
}

## str2lang exactly as GNU's single-expression parse arrangement.
str2lang <- function(s) parse(text = s, keep.source = FALSE)[[1L]]

## GNU's R-level str2expression arrangement exactly — the expression-vector
## parse companion to str2lang.
str2expression <- function(text) parse(text = text, keep.source = FALSE)
