shQuote <- function (string, type = c("sh", "csh", "cmd", "cmd2"))
{
    if (missing(type) && .Platform$OS.type == "windows")
        type <- "cmd"
    type <- match.arg(type)
    if (type == "cmd") {
        string <- gsub("(\\\\*)\"", "\\1\\1\\\\\"", string)
        string <- sub("(\\\\+)$", "\\1\\1", string)
        paste0("\"", string, "\"", recycle0 = TRUE)
    }
    else if (type == "cmd2")
        gsub("([()%!^\"<>&|])", "^\\1", string)
    else if (!any(grepl("'", string)))
        paste0("'", string, "'", recycle0 = TRUE)
    else if (type == "sh")
        paste0("\"", gsub("([\"$`\\])", "\\\\\\1", string), "\"")
    else if (!any(grepl("([$`])", string)))
        paste0("\"", gsub("([\"!\\])", "\\\\\\1", string), "\"")
    else paste0("'", gsub("'", "'\"'\"'", string, fixed = TRUE),
        "'")
}


## GNU's R.home component lattice exactly as base arranges, with rport's
## resident installation root standing in for .Internal(R.home()). The
## environment overrides keep GNU's documented R_SHARE_DIR/R_DOC_DIR/
## R_INCLUDE_DIR behavior because downstream package code probes those
## paths rather than the root itself.
R.home <- function(component = "home") {
    rh <- "/rport/R"
    switch(component,
        home = rh,
        bin = if (.Platform$OS.type == "windows" && nzchar(p <- .Platform$r_arch))
            file.path(rh, component, p) else file.path(rh, component),
        share = if (nzchar(p <- Sys.getenv("R_SHARE_DIR"))) p else file.path(rh, component),
        doc = if (nzchar(p <- Sys.getenv("R_DOC_DIR"))) p else file.path(rh, component),
        include = if (nzchar(p <- Sys.getenv("R_INCLUDE_DIR"))) p else file.path(rh, component),
        modules = if (nzchar(p <- .Platform$r_arch)) file.path(rh, component, p) else file.path(rh, component),
        file.path(rh, component)
    )
}
