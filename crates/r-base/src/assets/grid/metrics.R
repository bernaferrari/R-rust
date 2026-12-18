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
grobWidth <- function(x) .metricUnit(list(.metricGrob(x)), 21L)
grobHeight <- function(x) .metricUnit(list(.metricGrob(x)), 22L)
stringAscent <- function(string) stringHeight(string)
stringDescent <- function(string) unit(rep(0, length(.labels(string))), "inches")
grobAscent <- function(x) grobHeight(x)
grobDescent <- function(x) unit(0, "inches")
grobX <- function(x, theta) {
    if (!is.grob(x)) x <- .metricGrob(x)
    xDetails(x, theta)
}
grobY <- function(x, theta) {
    if (!is.grob(x)) x <- .metricGrob(x)
    yDetails(x, theta)
}
calcStringMetric <- function(text) {
    lbl <- .labels(text)
    sz <- .fontSize(NULL)
    w <- .measureText(lbl, sz, FALSE)
    h <- .measureText(lbl, sz, TRUE)
    list(ascent = h, descent = rep(0, length(lbl)), width = w)
}
isClosed <- function(x, ...) UseMethod("isClosed")
isClosed.default <- function(x, ...) FALSE
isClosed.polygon <- function(x, ...) TRUE
isClosed.rect <- function(x, ...) TRUE
isClosed.circle <- function(x, ...) TRUE
arcCurvature <- function(theta) tan(theta * pi / 360)
resolveRasterSize <- function(raster, width = NULL, height = NULL) {
    dimr <- dim(raster)
    aspect <- if (length(dimr) == 2L && dimr[1L] > 0) dimr[2L] / dimr[1L] else 1
    if (is.null(width) && is.null(height)) list(width = unit(1, "npc"), height = unit(1 / aspect, "npc"))
    else if (is.null(width)) list(width = height, height = height)
    else if (is.null(height)) list(width = width, height = width)
    else list(width = width, height = height)
}
gridCoords <- function(x, y) structure(list(x = as.numeric(x), y = as.numeric(y)), class = "GridCoords")
emptyCoords <- structure(list(x = numeric(), y = numeric()), class = "GridCoords")
isEmptyCoords <- function(coords) {
    if (inherits(coords, "GridCoords")) !length(coords$x) && !length(coords$y)
    else if (is.list(coords)) all(vapply(coords, isEmptyCoords, logical(1L)))
    else TRUE
}
gridGrobCoords <- function(x, name, rule = NULL)
    structure(x, name = name, rule = rule, class = "GridGrobCoords")
emptyGrobCoords <- function(name) gridGrobCoords(list(), name)
gridGTreeCoords <- function(x, name) structure(x, name = name, class = "GridGTreeCoords")
emptyGTreeCoords <- function(name) gridGTreeCoords(list(), name)
grobCoords <- function(x, closed, ...) UseMethod("grobCoords")
grobCoords.grob <- function(x, closed, ...) emptyGrobCoords(x$name)
grobPoints <- grobCoords
.metricGrob <- function(x) {
    if (is.grob(x)) return(x)
    if (!inherits(x, "gPath")) x <- gPath(as.character(x))
    if (x$n != 1L) stop("'gPath' must have depth 1 in 'grobwidth/height' units")
    x
}

.metricContext <- new.env(parent = emptyenv())
.pathExtent <- function(path, height) {
    name <- path$name
    parent <- .metricContext$parent
    item <- if (is.null(parent)) .Internal(rportGrid("grob", name))
            else getGrob(parent, path, strict = TRUE)
    if (is.null(item)) stop(paste0("grob '", name, "' not found"))
    previous <- .metricContext$resolving
    if (name %in% previous) stop("cyclic grid grob metric")
    assign("resolving", c(previous, name), envir = .metricContext)
    on.exit(assign("resolving", previous, envir = .metricContext))
    .grobExtent(item, height)
}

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
    if (inherits(x, "gTree")) return(0)
    if (inherits(x, "circle") || inherits(x, "rect")) {
        # Each record denotes one bounding box, even when a grob draws
        # several shapes. Recycle each coordinate as the drawing loop does.
        circle <- inherits(x, "circle")
        n <- max(length(x$x), length(x$y), if (circle) length(x$r)
                 else max(length(x$width), length(x$height)))
        px <- rep_len(convertX(x$x, "inches", TRUE), n)
        py <- rep_len(convertY(x$y, "inches", TRUE), n)
        if (circle) {
            rx <- rep_len(convertWidth(x$r, "inches", TRUE), n)
            ry <- rep_len(convertHeight(x$r, "inches", TRUE), n)
            r <- pmin(abs(rx), abs(ry))
            loc <- if (height) py else px
            lo <- loc - r
            hi <- loc + r
            valid <- is.finite(px) & is.finite(py) & is.finite(r)
        } else {
            w <- rep_len(convertWidth(x$width, "inches", TRUE), n)
            h <- rep_len(convertHeight(x$height, "inches", TRUE), n)
            left <- px - w * rep_len(resolveHJust(x$just, x$hjust), n)
            bottom <- py - h * rep_len(resolveVJust(x$just, x$vjust), n)
            valid <- is.finite(left) & is.finite(bottom) & is.finite(w) & is.finite(h)
            lo <- if (height) bottom else left
            hi <- lo + if (height) h else w
        }
        if (!any(valid)) return(0)
        edges <- c(lo[valid], hi[valid])
        return(max(edges) - min(edges))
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
            # One metric record measures the first label; a vector of records
            # is distinct from a single character vector supplied as data.
            label <- u[[2L]]
            if (is.expression(label)) stop("grid plotmath metrics are unsupported")
            if (!length(label)) stop("empty grid text metric")
            extent <- .measureText(.labels(label[1L]), .fontSize(NULL), code == 15L)
        } else if (code %in% c(21L, 22L)) {
            item <- u[[2L]]
            extent <- if (inherits(item, "gPath")) .pathExtent(item, code == 22L)
                      else .grobExtent(item, code == 22L)
        } else return(u)
        list(u[[1L]] * extent, NULL, 2L)
    })
    structure(items, class = c("unit", "unit_v2"))
}
