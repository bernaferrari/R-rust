## Wrap primitive parse to support reading from connections (including pushBack).
.parse_prim <- parse
parse <- function(file = "", n = NULL, text = NULL, prompt = "?",
                  keep.source = getOption("keep.source"), srcfile = NULL,
                  encoding = "unknown") {
    if (is.null(text) && inherits(file, "connection")) {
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
                    if (length(res) >= n_target) break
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
    mc <- match.call()
    mc[[1L]] <- .parse_prim
    eval.parent(mc)
}

## str2lang exactly as GNU's single-expression parse arrangement.
str2lang <- function(s) parse(text = s, keep.source = FALSE)[[1L]]

## GNU's R-level str2expression arrangement exactly — the expression-vector
## parse companion to str2lang.
str2expression <- function(text) parse(text = text, keep.source = FALSE)

