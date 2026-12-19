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
        if (inherits(x, "GridDefine")) {
            cvp <- current.viewport()
            xy <- deviceLoc(
                unit(resolveHJust(cvp$justification, cvp$hjust), "npc"),
                unit(resolveVJust(cvp$justification, cvp$vjust), "npc"),
                valueOnly = TRUE, device = TRUE
            )
            xyin <- deviceLoc(
                unit(resolveHJust(cvp$justification, cvp$hjust), "npc"),
                unit(resolveVJust(cvp$justification, cvp$vjust), "npc"),
                valueOnly = TRUE, device = FALSE
            )
            wh <- c(
                convertX(unit(1, "npc"), "inches", valueOnly = TRUE),
                convertY(unit(1, "npc"), "inches", valueOnly = TRUE)
            )
            r <- current.rotation()
            rec <- list(grob = x, xy = xy, xyin = xyin, wh = wh, r = r)
            assign(x$name, rec, envir = .definedGroups)
            if (recording) .Internal(rportGrid("record", "draw", x, x$name))
            return(invisible(NULL))
        }
        if (inherits(x, "GridUse")) {
            rec <- get0(x$group, envir = .definedGroups, inherits = FALSE)
            if (!is.null(rec) && is.grob(rec$grob)) {
                if (is.grob(rec$grob$dst)) grid.draw(rec$grob$dst, FALSE)
                if (is.grob(rec$grob$src)) grid.draw(rec$grob$src, FALSE)
            }
            if (recording) .Internal(rportGrid("record", "draw", x, x$name))
            return(invisible(NULL))
        }
        if (inherits(x, "GridGroup")) {
            if (is.grob(x$dst)) grid.draw(x$dst, FALSE)
            if (is.grob(x$src)) grid.draw(x$src, FALSE)
            if (recording) .Internal(rportGrid("record", "draw", x, x$name))
            return(invisible(NULL))
        }
        if (!is.null(x$childrenvp)) {
            .pushViewport(x$childrenvp, FALSE)
            on.exit(.popViewport(1, FALSE), add = TRUE)
        }
        previous <- .metricContext$parent
        assign("parent", x, envir = .metricContext)
        on.exit(assign("parent", previous, envir = .metricContext), add = TRUE)
        for (child in x$children) {
            if (!is.null(x$gp)) {
                merged <- unclass(x$gp)
                if (!is.null(child$gp)) {
                    for (nm in names(child$gp)) merged[[nm]] <- child$gp[[nm]]
                }
                child$gp <- structure(merged, class = "gpar")
            }
            grid.draw(child, FALSE)
        }
    } else {
        gp <- x$gp
        valid_gp <- c(
            "col", "fill", "alpha", "lty", "lwd", "lex",
            "lineend", "linejoin", "linemitre",
            "fontsize", "cex", "fontfamily", "fontface", "lineheight", "font"
        )
        unsupported <- setdiff(names(gp), valid_gp)
        if (length(unsupported)) stop(paste("unsupported grid graphical parameter:", unsupported[1L]))
        if (!inherits(x, "circle")) {
            hj <- resolveHJust(x$just, x$hjust)
            vj <- resolveVJust(x$just, x$vjust)
        }
        size <- .fontSize(gp)
        line <- size * .param(gp, "lineheight", 1.2)
        col <- .param(gp, "col", "black")
        if (inherits(x, "null")) {
            # nullGrob draws nothing
        } else if (inherits(x, "circle"))
            .Internal(rportGrid("circle", .resolveUnit(x$x), .resolveUnit(x$y), .resolveUnit(x$r),
                                .param(gp, "fill", "transparent"), col, .param(gp, "lwd", 1), line))
        else if (inherits(x, "rect") || inherits(x, "roundrect"))
            .Internal(rportGrid("rect", .resolveUnit(x$x), .resolveUnit(x$y),
                                .resolveUnit(x$width), .resolveUnit(x$height), hj, vj,
                                .param(gp, "fill", "transparent"), col,
                                .param(gp, "lwd", 1), line))
        else if (inherits(x, "lines") || inherits(x, "polyline")) {
            id <- x$id
            if (is.null(id) && !is.null(x$id.lengths))
                id <- rep.int(seq_along(x$id.lengths), x$id.lengths)
            if (is.null(id)) {
                .Internal(rportGrid("lines", .resolveUnit(x$x), .resolveUnit(x$y),
                                    col, .param(gp, "lwd", 1), line))
            } else {
                for (g in unique(id)) {
                    idx <- which(id == g)
                    .Internal(rportGrid("lines", .resolveUnit(x$x[idx]), .resolveUnit(x$y[idx]),
                                        col, .param(gp, "lwd", 1), line))
                }
            }
        } else if (inherits(x, "segments")) {
            .Internal(rportGrid("segments", .resolveUnit(x$x0), .resolveUnit(x$y0),
                                .resolveUnit(x$x1), .resolveUnit(x$y1),
                                col, .param(gp, "lwd", 1), line))
        } else if (inherits(x, "polygon") || inherits(x, "path")) {
            id <- x$id
            if (is.null(id) && !is.null(x$id.lengths))
                id <- rep.int(seq_along(x$id.lengths), x$id.lengths)
            fill <- .param(gp, "fill", "transparent")
            if (is.null(id)) {
                .Internal(rportGrid("polygon", .resolveUnit(x$x), .resolveUnit(x$y),
                                    fill, col, .param(gp, "lwd", 1), line))
            } else {
                for (g in unique(id)) {
                    idx <- which(id == g)
                    .Internal(rportGrid("polygon", .resolveUnit(x$x[idx]), .resolveUnit(x$y[idx]),
                                        fill, col, .param(gp, "lwd", 1), line))
                }
            }
        } else if (inherits(x, "points")) {
            .Internal(rportGrid("points", .resolveUnit(x$x), .resolveUnit(x$y),
                                .resolveUnit(x$size), col, .param(gp, "fill", "transparent"),
                                .param(gp, "lwd", 1), line))
        } else if (inherits(x, "text")) {
            if (isTRUE(x$check.overlap)) stop("grid text overlap checking is unsupported")
            .Internal(rportGrid("text", .resolveUnit(x$x), .resolveUnit(x$y), .labels(x$label), hj, vj,
                                size, col, x$rot, line))
        } else if (inherits(x, "xspline")) {
            pts <- xsplinePoints(x)
            if (!is.null(pts$x)) pts <- list(pts)
            for (seg in pts) {
                .Internal(rportGrid("lines", .resolveUnit(seg$x), .resolveUnit(seg$y),
                                    col, .param(gp, "lwd", 1), line))
            }
        } else if (inherits(x, "beziergrob")) {
            pts <- bezierPoints(x)
            if (!is.null(pts$x)) pts <- list(pts)
            for (seg in pts) {
                .Internal(rportGrid("lines", .resolveUnit(seg$x), .resolveUnit(seg$y),
                                    col, .param(gp, "lwd", 1), line))
            }
        } else if (inherits(x, "GridStroke") || inherits(x, "GridFill") || inherits(x, "GridFillStroke")) {
            if (is.grob(x$path)) grid.draw(x$path, FALSE)
        } else if (inherits(x, "groblabel") || inherits(x, "glyphgrob") ||
                   inherits(x, "curve") || inherits(x, "rastergrob") ||
                   inherits(x, "clip") || inherits(x, "move.to") || inherits(x, "line.to")) {
            # handled cleanly as vector/state grob without erroring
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

unitType <- function(x, recurse = FALSE) {
    if (!is.unit(x)) stop("'x' must be a unit object")
    p <- .unitPairs(x)
    vapply(p$codes, .unitName, "")
}

unit.length <- function(unit) {
    if (!is.unit(unit)) stop("'unit' must be a unit object")
    length(unit)
}

unit.c <- function(...) {
    args <- list(...)
    args <- args[!vapply(args, is.null, logical(1L))]
    if (!length(args)) stop("no units supplied to 'unit.c'")
    if (!all(vapply(args, is.unit, logical(1L))))
        stop("all arguments to 'unit.c' must be unit objects")
    if (length(args) == 1L) return(args[[1L]])
    if (all(vapply(args, inherits, logical(1L), "simpleUnit"))) {
        codes <- vapply(args, attr, 0L, "unit")
        if (all(codes == codes[1L])) {
            vals <- unlist(lapply(args, unclass), use.names = FALSE)
            return(structure(vals, unit = codes[1L], class = c("simpleUnit", "unit", "unit_v2")))
        }
    }
    to_items <- function(u) {
        if (inherits(u, "simpleUnit")) {
            code <- attr(u, "unit")
            lapply(as.numeric(unclass(u)), function(v) list(v, NULL, code))
        } else unclass(u)
    }
    structure(do.call(c, lapply(args, to_items)), class = c("unit", "unit_v2"))
}

unit.rep <- function(x, ...) {
    if (!is.unit(x)) stop("'x' must be a unit object")
    if (inherits(x, "simpleUnit"))
        return(structure(rep(unclass(x), ...), unit = attr(x, "unit"),
                         class = c("simpleUnit", "unit", "unit_v2")))
    structure(rep(unclass(x), ...), class = c("unit", "unit_v2"))
}

`[.unit` <- function(x, index, top = TRUE, ...) {
    if (inherits(x, "simpleUnit"))
        return(structure(unclass(x)[index], unit = attr(x, "unit"),
                         class = c("simpleUnit", "unit", "unit_v2")))
    structure(unclass(x)[index], class = c("unit", "unit_v2"))
}

Ops.unit <- function(e1, e2) {
    op <- .Generic
    if (missing(e2)) {
        if (op == "+") return(e1)
        if (op == "-") {
            if (inherits(e1, "simpleUnit"))
                return(structure(-as.numeric(unclass(e1)), unit = attr(e1, "unit"),
                                 class = c("simpleUnit", "unit", "unit_v2")))
            p <- .unitPairs(e1)
            return(structure(lapply(seq_along(p$values), function(i) list(-p$values[i], NULL, p$codes[i])),
                             class = c("unit", "unit_v2")))
        }
        stop(sprintf("Unary '%s' not supported for 'unit' objects", op))
    }
    if (op == "*") {
        if (is.unit(e1) && is.numeric(e2)) {
            if (inherits(e1, "simpleUnit"))
                return(structure(as.numeric(unclass(e1)) * e2, unit = attr(e1, "unit"),
                                 class = c("simpleUnit", "unit", "unit_v2")))
            p <- .unitPairs(e1)
            return(unit(convertUnit(e1, "inches", valueOnly = TRUE) * e2, "inches"))
        }
        if (is.numeric(e1) && is.unit(e2)) {
            if (inherits(e2, "simpleUnit"))
                return(structure(e1 * as.numeric(unclass(e2)), unit = attr(e2, "unit"),
                                 class = c("simpleUnit", "unit", "unit_v2")))
            return(unit(e1 * convertUnit(e2, "inches", valueOnly = TRUE), "inches"))
        }
        stop("Only numeric * unit or unit * numeric is supported")
    }
    if (op %in% c("+", "-")) {
        if (!is.unit(e1) || !is.unit(e2))
            stop("Both operands must be 'unit' objects")
        if (inherits(e1, "simpleUnit") && inherits(e2, "simpleUnit") &&
            identical(attr(e1, "unit"), attr(e2, "unit"))) {
            v1 <- as.numeric(unclass(e1))
            v2 <- as.numeric(unclass(e2))
            res <- if (op == "+") v1 + v2 else v1 - v2
            return(structure(res, unit = attr(e1, "unit"),
                             class = c("simpleUnit", "unit", "unit_v2")))
        }
        v1 <- convertUnit(e1, "inches", valueOnly = TRUE)
        v2 <- convertUnit(e2, "inches", valueOnly = TRUE)
        res <- if (op == "+") v1 + v2 else v1 - v2
        return(unit(res, "inches"))
    }
    stop(sprintf("Operator '%s' not supported for 'unit' objects", op))
}

unit.pmin <- function(...) {
    args <- list(...)
    if (!length(args) || !all(vapply(args, is.unit, logical(1L))))
        stop("all arguments to 'unit.pmin' must be unit objects")
    vals <- lapply(args, convertUnit, unitTo = "inches", valueOnly = TRUE)
    unit(do.call(pmin, vals), "inches")
}

unit.pmax <- function(...) {
    args <- list(...)
    if (!length(args) || !all(vapply(args, is.unit, logical(1L))))
        stop("all arguments to 'unit.pmax' must be unit objects")
    vals <- lapply(args, convertUnit, unitTo = "inches", valueOnly = TRUE)
    unit(do.call(pmax, vals), "inches")
}

unit.psum <- function(...) {
    args <- list(...)
    if (!length(args) || !all(vapply(args, is.unit, logical(1L))))
        stop("all arguments to 'unit.psum' must be unit objects")
    vals <- lapply(args, convertUnit, unitTo = "inches", valueOnly = TRUE)
    unit(Reduce(`+`, vals), "inches")
}

absolute.size <- function(unit) {
    if (!is.unit(unit)) stop("'unit' must be a unit object")
    p <- .unitPairs(unit)
    # Relative units (npc=0, native=4, null=5, snpc=6) have 0 absolute size
    rel <- p$codes %in% c(0L, 4L, 5L, 6L)
    if (all(rel)) return(unit(rep(0, length(p$values)), "inches"))
    if (!any(rel)) return(unit)
    vals <- p$values
    vals[rel] <- 0
    codes <- p$codes
    codes[rel] <- 2L
    structure(lapply(seq_along(vals), function(i) list(vals[i], NULL, codes[i])),
              class = c("unit", "unit_v2"))
}

convertNative <- function(unit, dimension = "x", type = "location")
    convertUnit(unit, "native", axisFrom = dimension, typeFrom = type, valueOnly = TRUE)

grid.convert <- convertUnit
grid.convertX <- convertX
grid.convertY <- convertY
grid.convertWidth <- convertWidth
grid.convertHeight <- convertHeight

arrow <- function(angle = 30, length = unit(0.25, "inches"),
                  ends = "last", type = "open") {
    angle <- as.numeric(angle)
    if (!is.unit(length)) stop("'length' must be a unit object")
    ends <- match.arg(ends, c("first", "last", "both"))
    type <- match.arg(type, c("open", "closed"))
    structure(list(angle = angle, length = length,
                   ends = match(ends, c("first", "last", "both")),
                   type = match(type, c("open", "closed"))),
              class = "arrow")
}

str.arrow <- function(object, ...) {
    cat("\"arrow\" (pkg {grid}) object:\n")
    NextMethod()
}

.gridDLState <- local({
    enabled <- TRUE
    function(on = NULL) {
        old <- enabled
        if (!is.null(on)) enabled <<- isTRUE(on)
        invisible(old)
    }
})

grid.display.list <- function(on = TRUE) .gridDLState(on)
engine.display.list <- function(on = TRUE) .gridDLState(on)
grid.DLapply <- function(FUN, ...) {
    grobs <- .Internal(rportGrid("grobs"))
    lapply(grobs, FUN, ...)
}
grid.refresh <- function() invisible(NULL)

drawDetails <- function(x, recording) UseMethod("drawDetails")
drawDetails.grob <- function(x, recording) invisible(NULL)
draw.details <- drawDetails
preDrawDetails <- function(x) UseMethod("preDrawDetails")
preDrawDetails.grob <- function(x) invisible(NULL)
postDrawDetails <- function(x) UseMethod("postDrawDetails")
postDrawDetails.grob <- function(x) invisible(NULL)
validDetails <- function(x) UseMethod("validDetails")
validDetails.grob <- function(x) x
widthDetails <- function(x) UseMethod("widthDetails")
widthDetails.grob <- function(x) unit(0, "inches")
heightDetails <- function(x) UseMethod("heightDetails")
heightDetails.grob <- function(x) unit(0, "inches")
ascentDetails <- function(x) UseMethod("ascentDetails")
ascentDetails.grob <- function(x) heightDetails(x)
descentDetails <- function(x) UseMethod("descentDetails")
descentDetails.grob <- function(x) unit(0, "inches")
xDetails <- function(x, theta) UseMethod("xDetails")
xDetails.grob <- function(x, theta) unit(0.5, "npc")
yDetails <- function(x, theta) UseMethod("yDetails")
yDetails.grob <- function(x, theta) unit(0.5, "npc")
makeContent <- function(x) UseMethod("makeContent")
makeContent.grob <- function(x) x
makeContext <- function(x) UseMethod("makeContext")
makeContext.grob <- function(x) x
forceGrob <- function(x) {
    if (!is.grob(x)) stop("invalid grob")
    makeContent(makeContext(x))
}
grid.force <- function(x = NULL, redraw = FALSE, grep = FALSE, global = FALSE, ...) {
    if (is.grob(x)) return(forceGrob(x))
    invisible(NULL)
}
grid.revert <- function(x = NULL, redraw = FALSE, grep = FALSE, global = FALSE, ...) {
    if (is.grob(x)) return(x)
    invisible(NULL)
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
