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
                millimeter=7L, millimeters=7L, point=8L, pt=8L, char=18L,
                strwidth=14L, strheight=15L, grobwidth=21L, grobheight=22L)
.metricCodes <- c(14L, 15L, 21L, 22L)
unit <- function(x, units, data = NULL) {
    if (is.unit(x)) return(x)
    values <- as.numeric(x)
    units <- as.character(units)
    if (!length(values) || !length(units)) stop("'x' and 'units' must have length > 0")
    if (is.null(data)) data <- list(NULL)
    else if (is.language(data)) data <- list(as.expression(data))
    else if (is.character(data) || is.grob(data) || inherits(data, "gPath")) data <- list(data)
    codes <- unname(.unitCodes[match(units, names(.unitCodes))])
    if (anyNA(codes)) stop("Invalid unit")
    # GNU evaluates data, then discards it for a single plain unit type.
    if (length(codes) == 1L && !(codes %in% .metricCodes))
        return(structure(values, unit = codes[1L], class = c("simpleUnit", "unit", "unit_v2")))
    n <- max(length(values), length(codes))
    # A scalar data record recycles. Extra records are ignored.
    if (is.pairlist(data)) stop("LENGTH or similar applied to pairlist object")
    if (length(data) != 1L && length(data) < n)
        stop("data must be either NULL, have length 1, or match the length of the final unit vector")
    if (!is.list(data))
        stop(paste0("VECTOR_ELT() can only be applied to a 'list', not a '", typeof(data), "'"))
    items <- lapply(seq_len(n), function(i) {
        code <- codes[1L + ((i - 1L) %% length(codes))]
        item <- data[[if (length(data) == 1L) 1L else i]]
        if (code %in% c(14L, 15L)) {
            if (!is.character(item) && !is.expression(item))
                stop("no string supplied for 'strwidth/height' unit")
        } else if (code %in% c(21L, 22L)) {
            if (is.character(item)) item <- gPath(item)
            if (inherits(item, "gPath")) {
                if (item$n != 1L) stop("'gPath' must have depth 1 in 'grobwidth/height' units")
            } else if (!is.grob(item)) stop("no 'grob' supplied for 'grobwidth/height' unit")
        } else if (!is.null(item)) stop("non-NULL value supplied for plain unit")
        list(values[1L + ((i - 1L) %% length(values))], item, code)
    })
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
        previous <- .metricContext$parent
        assign("parent", x, envir = .metricContext)
        on.exit(assign("parent", previous, envir = .metricContext), add = TRUE)
        for (child in x$children) grid.draw(child, FALSE)
    } else {
        gp <- x$gp
        unsupported <- setdiff(names(gp), c("col", "fill", "fontsize", "cex", "lineheight", "lwd"))
        if (length(unsupported)) stop(paste("unsupported grid graphical parameter:", unsupported[1L]))
        if (!inherits(x, "circle")) {
            hj <- resolveHJust(x$just, x$hjust)
            vj <- resolveVJust(x$just, x$vjust)
        }
        size <- .fontSize(gp)
        line <- size * .param(gp, "lineheight", 1.2)
        col <- .param(gp, "col", "black")
        if (inherits(x, "circle"))
            .Internal(rportGrid("circle", .resolveUnit(x$x), .resolveUnit(x$y), .resolveUnit(x$r),
                                .param(gp, "fill", "transparent"), col, .param(gp, "lwd", 1), line))
        else if (inherits(x, "rect"))
            .Internal(rportGrid("rect", .resolveUnit(x$x), .resolveUnit(x$y),
                                .resolveUnit(x$width), .resolveUnit(x$height), hj, vj,
                                .param(gp, "fill", "transparent"), col,
                                .param(gp, "lwd", 1), line))
        else if (inherits(x, "text")) {
            if (isTRUE(x$check.overlap)) stop("grid text overlap checking is unsupported")
            .Internal(rportGrid("text", .resolveUnit(x$x), .resolveUnit(x$y), .labels(x$label), hj, vj,
                                size, col, x$rot, line))
        } else stop("unsupported grid grob")
    }
    if (recording) .Internal(rportGrid("record", "draw", x, x$name))
    invisible(NULL)
}

get.gpar <- function(names = NULL) {
    font <- .Internal(rportGrid("font"))
    gp <- list(fill = "transparent", col = "black", lty = "solid", lwd = 1,
               cex = font[2L], fontsize = font[1L], lineheight = 1.2,
               font = 1L, fontfamily = "", alpha = 1, lineend = "round",
               linejoin = "round", linemitre = 10, lex = 1)
    if (!is.null(names)) {
        if (!is.character(names) || !all(names %in% names(gp)))
            stop("must specify only valid 'gpar' names")
        gp <- gp[names]
    }
    structure(gp, class = "gpar")
}
print.gpar <- function(x, ...) {
    print(unclass(x), ...)
    invisible(x)
}

.unitNames <- c("npc", "cm", "inches", "lines", "native", "null", "snpc", "mm",
                "points", "picas", "bigpts", "dida", "cicero", "scaledpts",
                "strwidth", "strheight", NA, NA, "char", NA, NA, "grobwidth", "grobheight")
.unitName <- function(code) .unitNames[code + 1L]
.unitPairs <- function(x) {
    if (inherits(x, "simpleUnit"))
        return(list(values = as.numeric(unclass(x)),
                    codes = rep(attr(x, "unit"), length(x))))
    list(values = vapply(unclass(x), function(u) u[[1L]], 0),
         codes = vapply(unclass(x), function(u) u[[3L]], 0L))
}
as.character.unit <- function(x, ...) {
    p <- .unitPairs(x)
    paste0(as.character(p$values), vapply(p$codes, .unitName, ""))
}
print.unit <- function(x, ...) {
    print(as.character(x), quote = FALSE, ...)
    invisible(x)
}

# Convert against the active viewport on the current device.
.unitInches <- function(value, code, extent, fs) {
    switch(as.character(code),
           "0" = , "4" = value * extent,
           "1" = value / 2.54,
           "2" = value,
           "3" = value * fs * 1.2 / 72,
           "5" = 0 * value,
           "6" = value * min(.Internal(rportGrid("inches"))),
           "7" = value / 25.4,
           "8" = value / 72.27,
           "9" = value * 12 / 72.27,
           "10" = value / 72,
           "11" = value * 1238 / 1157 / 72.27,
           "12" = value * 12 * 1238 / 1157 / 72.27,
           "13" = value / 65536 / 72.27,
           "18" = value * fs / 72,
           stop("unsupported grid unit conversion"))
}
convertUnit <- function(x, unitTo, axisFrom = "x", typeFrom = "location",
                        axisTo = axisFrom, typeTo = typeFrom, valueOnly = FALSE) {
    if (!is.unit(x)) stop("'x' argument must be a unit object")
    codeTo <- .unitCodes[match(unitTo, names(.unitCodes))]
    if (anyNA(codeTo)) stop("invalid 'unitTo' argument")
    if (any(codeTo %in% .metricCodes)) stop("invalid unit or unit not yet implemented")
    din <- .Internal(rportGrid("inches"))
    extentFrom <- if (axisFrom == "x") din[1L] else din[2L]
    extentTo <- if (axisTo == "x") din[1L] else din[2L]
    fs <- .fontSize(NULL)
    p <- .unitPairs(.resolveUnit(x))
    inches <- mapply(.unitInches, p$values, p$codes,
                     MoreArgs = list(extent = extentFrom, fs = fs))
    per <- .unitInches(1, unname(codeTo), extentTo, fs)
    value <- as.numeric(inches / per)
    if (valueOnly) value else unit(value, unitTo)
}
convertX <- function(x, unitTo, valueOnly = FALSE)
    convertUnit(x, unitTo, "x", "location", "x", "location", valueOnly = valueOnly)
convertY <- function(x, unitTo, valueOnly = FALSE)
    convertUnit(x, unitTo, "y", "location", "y", "location", valueOnly = valueOnly)
convertWidth <- function(x, unitTo, valueOnly = FALSE)
    convertUnit(x, unitTo, "x", "dimension", "x", "dimension", valueOnly = valueOnly)
convertHeight <- function(x, unitTo, valueOnly = FALSE)
    convertUnit(x, unitTo, "y", "dimension", "y", "dimension", valueOnly = valueOnly)

# grid.pretty: GEPretty's tick coverage expanded as CreateAtVector.
grid.pretty <- function(range, n = 5) {
    if (!is.numeric(range)) stop("'range' must be numeric")
    ap <- grDevices:::.axisPars(range, FALSE, n)
    seq.int(ap$axp[1L], ap$axp[2L], length.out = ap$n + 1L)
}

# This embedded namespace has no package directory or dynamic library.
.__NAMESPACE__. <- new.env(parent = emptyenv())
.__NAMESPACE__.$spec <- c(name = "grid", version = as.character(getRversion()))
.__NAMESPACE__.$path <- ""
.__NAMESPACE__.$imports <- list(base = TRUE,
    grDevices = c(graphics.off = "graphics.off", .axisPars = ".axisPars"))

.onUnload <- function(libpath) {
    # GNU grid/R/zzz.R checks even closed device slots. Their saved
    # display lists must not be replayed against a new grid namespace.
    if (length(.Devices) > 1L)
        warning("shutting down all devices when unloading 'grid' namespace",
                call. = FALSE)
    grDevices::graphics.off()
}
