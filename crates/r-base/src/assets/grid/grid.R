# Public grid objects live in this package's namespace. Drawing goes to the
# current session's graphics device, in big points measured from bottom left.
is.unit <- function(x) inherits(x, "unit")
is.grob <- function(x) inherits(x, "grob")
is.gpar <- function(x) inherits(x, "gpar")
gpar <- function(...) structure(list(...), class = "gpar")

.unitCodes <- c(npc=0L, cm=1L, inches=2L, lines=3L, native=4L, null=5L, snpc=6L,
                mm=7L, points=8L, picas=9L, bigpts=10L, dida=11L, cicero=12L, scaledpts=13L,
                centimetre=1L, centimetres=1L, centimeter=1L, centimeters=1L,
                "in"=2L, inch=2L, line=3L, millimetre=7L, millimetres=7L,
                millimeter=7L, millimeters=7L, point=8L, pt=8L)
unit <- function(x, units, data = NULL) {
    if (is.unit(x)) return(x)
    if (!length(x) || !length(units)) stop("'x' and 'units' must have length > 0")
    if (!is.null(data)) stop("data-dependent grid units are unsupported")
    codes <- unname(.unitCodes[match(as.character(units), names(.unitCodes))])
    if (anyNA(codes)) stop("invalid unit")
    values <- as.numeric(x)
    if (length(codes) == 1L)
        return(structure(values, unit = codes[1L], class = c("simpleUnit", "unit", "unit_v2")))
    n <- max(length(values), length(codes))
    items <- lapply(seq_len(n), function(i)
        list(values[1L + ((i - 1L) %% length(values))], NULL,
             codes[1L + ((i - 1L) %% length(codes))]))
    structure(items, class = c("unit", "unit_v2"))
}

.nextName <- local({
    index <- 0
    function(cl) { index <<- index + 1; paste("GRID", cl, index, sep = ".") }
})
grob <- function(..., name = NULL, gp = NULL, vp = NULL, cl = NULL) {
    if (!is.null(gp) && !is.gpar(gp)) stop("invalid 'gp' slot")
    classes <- c(cl, "grob", "gDesc")
    if (is.null(name)) name <- .nextName(classes[1L])
    structure(list(..., name = as.character(name), gp = gp, vp = vp), class = classes)
}

grid.newpage <- function(recording = TRUE, clearGroups = TRUE) {
    .Internal(rportGrid("newpage"))
    if (recording) .Internal(rportGrid("record", "page", NULL))
    invisible(NULL)
}
.param <- function(gp, key, default) {
    value <- gp[[key]]
    if (is.null(value)) default else value
}
grid.draw <- function(x, recording = TRUE) {
    if (is.null(x)) return(invisible(NULL))
    if (!is.grob(x)) stop("invalid grid object")
    if (!is.null(x$vp)) {
        .pushViewport(x$vp, FALSE)
        on.exit(.popViewport(1, FALSE), add = TRUE)
    }
    if (inherits(x, "gTree")) {
        if (!is.null(x$gp)) stop("inherited gTree parameters are unsupported")
        for (child in x$children) grid.draw(child, FALSE)
    } else {
        gp <- x$gp
        unsupported <- setdiff(names(gp), c("col", "fill", "fontsize", "cex", "lineheight", "lwd"))
        if (length(unsupported)) stop(paste("unsupported grid graphical parameter:", unsupported[1L]))
        hj <- resolveHJust(x$just, x$hjust)
        vj <- resolveVJust(x$just, x$vjust)
        size <- .param(gp, "fontsize", 12) * .param(gp, "cex", 1)
        line <- size * .param(gp, "lineheight", 1.2)
        col <- .param(gp, "col", "black")
        if (inherits(x, "rect"))
            .Internal(rportGrid("rect", x$x, x$y, x$width, x$height, hj, vj,
                                .param(gp, "fill", "transparent"), col,
                                .param(gp, "lwd", 1), line))
        else if (inherits(x, "text")) {
            if (isTRUE(x$check.overlap)) stop("grid text overlap checking is unsupported")
            .Internal(rportGrid("text", x$x, x$y, as.character(x$label), hj, vj,
                                size, col, x$rot, line))
        } else stop("unsupported grid grob")
    }
    if (recording) .Internal(rportGrid("record", "draw", x))
    invisible(NULL)
}

grid.pretty <- function(range, n = 5L) {
  if (!is.numeric(range))
      stop("'range' must be numeric")
  pretty(range, n)
}
