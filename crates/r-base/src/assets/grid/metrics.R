# Keep labels and grobs in the unit until conversion. The current viewport
# and its inherited font settings can change after a unit is constructed.
.metricUnit <- function(data, code) {
    if (!length(data)) stop("'x' and 'units' must have length > 0")
    structure(lapply(data, function(item) list(1, item, code)), class = c("unit", "unit_v2"))
}
.labels <- function(x) {
    labels <- as.character(x)
    labels[is.na(labels)] <- "NA"
    labels
}
stringWidth <- function(string) .metricUnit(.labels(string), 14L)
stringHeight <- function(string) .metricUnit(.labels(string), 15L)
grobWidth <- function(x) .metricUnit(list(x), 21L)
grobHeight <- function(x) .metricUnit(list(x), 22L)

.fontSize <- function(gp) {
    font <- .Internal(rportGrid("font"))
    .param(gp, "fontsize", font[1L]) * font[2L] * .param(gp, "cex", 1)
}
.measureText <- function(labels, size, height)
    .Internal(rportGrid("measure", labels, size, as.integer(height)))

.grobExtent <- function(x, height) {
    if (!is.grob(x)) stop("invalid grid object")
    if (!is.null(x$vp)) {
        .pushViewport(x$vp, FALSE)
        on.exit(.popViewport(1, FALSE), add = TRUE)
    }
    if (inherits(x, "circle")) {
        radius <- pmin(convertWidth(x$r, "inches", TRUE), convertHeight(x$r, "inches", TRUE))
        return(2 * radius)
    }
    if (inherits(x, "rect")) {
        if (height) return(convertHeight(x$height, "inches", TRUE))
        return(convertWidth(x$width, "inches", TRUE))
    }
    if (!inherits(x, "text")) stop("unsupported grid grob")
    count <- max(length(x$x), length(x$y))
    labels <- rep(.labels(x$label), length.out = count)
    size <- .fontSize(x$gp)
    w <- .measureText(labels, size, FALSE)
    h <- .measureText(labels, size, TRUE)
    theta <- x$rot * pi / 180
    dx <- w * (.5 - resolveHJust(x$just, x$hjust))
    dy <- h * (.5 - resolveVJust(x$just, x$vjust))
    if (height) {
        center <- convertY(x$y, "inches", TRUE) + dx * sin(theta) + dy * cos(theta)
        span <- w * abs(sin(theta)) + h * abs(cos(theta))
    } else {
        center <- convertX(x$x, "inches", TRUE) + dx * cos(theta) - dy * sin(theta)
        span <- w * abs(cos(theta)) + h * abs(sin(theta))
    }
    max(center + span / 2) - min(center - span / 2)
}

.resolveUnit <- function(x) {
    if (is.null(x) || inherits(x, "simpleUnit")) return(x)
    items <- lapply(unclass(x), function(u) {
        code <- u[[3L]]
        if (code %in% c(14L, 15L)) {
            extent <- .measureText(u[[2L]], .fontSize(NULL), code == 15L)
        } else if (code %in% c(21L, 22L)) {
            extent <- .grobExtent(u[[2L]], code == 22L)
        } else return(u)
        list(u[[1L]] * extent, NULL, 2L)
    })
    structure(items, class = c("unit", "unit_v2"))
}
