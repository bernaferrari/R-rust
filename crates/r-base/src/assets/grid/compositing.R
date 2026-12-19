# Compositing, patterns, gradients, masks, paths, affine group transforms,
# glyphs, curve point extraction, inspection, and high-level layout helpers.

.compositingOperators <- c(
    "clear", "source", "over", "in", "out", "atop",
    "dest", "dest.over", "dest.in", "dest.out", "dest.atop",
    "xor", "add", "saturate",
    "multiply", "screen", "overlay", "darken", "lighten",
    "color.dodge", "color.burn", "hard.light", "soft.light",
    "difference", "exclusion"
)

.opIndex <- function(x) {
    op <- match(x, .compositingOperators)
    if (is.na(op)) stop("Invalid compositing operator")
    as.integer(op)
}

.devUp <- function() TRUE

.mask <- function(fun, type) {
    types <- c("alpha", "luminance")
    idx <- match(type, types)
    if (is.na(idx)) stop("Invalid mask type")
    attr(fun, "type") <- as.integer(idx)
    fun
}

createMask <- function(mask, type = "alpha") {
    force(mask)
    maskFun <- function() {
        grid.draw(mask, recording = FALSE)
    }
    result <- list(f = .mask(maskFun, type), ref = NULL)
    class(result) <- "GridMask"
    result
}

as.mask <- function(x, type = c("alpha", "luminance")) {
    if (!is.grob(x)) stop("Only a grob can be converted to a mask")
    createMask(x, match.arg(type))
}

as.path <- function(x, gp = gpar(), rule = c("winding", "evenodd")) {
    if (!is.grob(x)) stop("Only a grob can be converted to a path")
    path <- list(grob = x, gp = gp, rule = match.arg(rule))
    class(path) <- "GridPath"
    path
}

linearGradient <- function(colours = c("black", "white"),
                           stops = seq(0, 1, length.out = length(colours)),
                           x1 = unit(0, "npc"), y1 = unit(0, "npc"),
                           x2 = unit(1, "npc"), y2 = unit(1, "npc"),
                           default.units = "npc",
                           extend = c("pad", "repeat", "reflect", "none"),
                           group = TRUE) {
    nstops <- max(length(colours), length(stops))
    if (nstops < 1) stop("colours and stops must be at least length 1")
    colours <- rep(colours, length.out = nstops)
    stops <- rep(stops, length.out = nstops)
    if (!is.unit(x1)) x1 <- unit(x1, default.units)
    if (!is.unit(x2)) x2 <- unit(x2, default.units)
    if (!is.unit(y1)) y1 <- unit(y1, default.units)
    if (!is.unit(y2)) y2 <- unit(y2, default.units)
    if (length(x1) != 1L || length(x2) != 1L || length(y1) != 1L || length(y2) != 1L)
        stop("x1, y1, x2, and y2 must all be length 1")
    grad <- list(
        x1 = x1, y1 = y1, x2 = x2, y2 = y2,
        stops = as.numeric(stops), colours = colours,
        extend = match.arg(extend), group = as.logical(group)
    )
    class(grad) <- c("GridLinearGradient", "GridPattern")
    grad
}

radialGradient <- function(colours = c("black", "white"),
                           stops = seq(0, 1, length.out = length(colours)),
                           cx1 = unit(0.5, "npc"), cy1 = unit(0.5, "npc"), r1 = unit(0, "npc"),
                           cx2 = unit(0.5, "npc"), cy2 = unit(0.5, "npc"), r2 = unit(0.5, "npc"),
                           default.units = "npc",
                           extend = c("pad", "repeat", "reflect", "none"),
                           group = TRUE) {
    nstops <- max(length(colours), length(stops))
    if (nstops < 1) stop("colours and stops must be at least length 1")
    colours <- rep(colours, length.out = nstops)
    stops <- rep(stops, length.out = nstops)
    if (!is.unit(cx1)) cx1 <- unit(cx1, default.units)
    if (!is.unit(cy1)) cy1 <- unit(cy1, default.units)
    if (!is.unit(r1)) r1 <- unit(r1, default.units)
    if (!is.unit(cx2)) cx2 <- unit(cx2, default.units)
    if (!is.unit(cy2)) cy2 <- unit(cy2, default.units)
    if (!is.unit(r2)) r2 <- unit(r2, default.units)
    if (length(cx1) != 1L || length(cx2) != 1L || length(cy1) != 1L ||
        length(cy2) != 1L || length(r1) != 1L || length(r2) != 1L)
        stop("cx1, cy1, cx2, cy2, r1, and r2 must all be length 1")
    grad <- list(
        cx1 = cx1, cy1 = cy1, r1 = r1, cx2 = cx2, cy2 = cy2, r2 = r2,
        stops = as.numeric(stops), colours = colours,
        extend = match.arg(extend), group = as.logical(group)
    )
    class(grad) <- c("GridRadialGradient", "GridPattern")
    grad
}

pattern <- function(grob, x = 0.5, y = 0.5, width = 1, height = 1,
                    default.units = "npc",
                    just = "centre", hjust = NULL, vjust = NULL,
                    extend = c("pad", "repeat", "reflect", "none"),
                    gp = gpar(fill = "transparent"), group = TRUE) {
    if (!is.unit(x)) x <- unit(x, default.units)
    if (!is.unit(y)) y <- unit(y, default.units)
    if (!is.unit(width)) width <- unit(width, default.units)
    if (!is.unit(height)) height <- unit(height, default.units)
    hjust <- resolveHJust(just, hjust)
    vjust <- resolveVJust(just, vjust)
    if (length(x) != 1L || length(y) != 1L || length(width) != 1L || length(height) != 1L)
        stop("x, y, width, and height must all be length 1")
    force(grob)
    if (!is.grob(grob)) stop("Pattern must be based on grob")
    if (is.null(gp$fill)) {
        gp$fill <- "transparent"
        warning("Missing pattern fill has been set to transparent")
    }
    patternFun <- function() {
        grid.draw(gTree(children = gList(grob), gp = gp), recording = FALSE)
    }
    pat <- list(
        f = patternFun, x = x, y = y, width = width, height = height,
        hjust = hjust, vjust = vjust, extend = match.arg(extend),
        group = as.logical(group)
    )
    class(pat) <- c("GridTilingPattern", "GridPattern")
    pat
}

strokeGrob <- function(x, ...) UseMethod("strokeGrob")
strokeGrob.grob <- function(x, name = NULL, gp = gpar(), vp = NULL, ...) {
    grob(path = x, name = name, gp = gp, vp = vp, cl = "GridStroke")
}
strokeGrob.GridPath <- function(x, name = NULL, vp = NULL, ...) {
    grob(path = x$grob, name = name, gp = x$gp, vp = vp, cl = "GridStroke")
}
grid.stroke <- function(...) {
    grid.draw(strokeGrob(...))
}

fillGrob <- function(x, ...) UseMethod("fillGrob")
fillGrob.grob <- function(x, rule = c("winding", "evenodd"), name = NULL,
                          gp = gpar(), vp = NULL, ...) {
    grob(path = x, rule = match.arg(rule), name = name, gp = gp, vp = vp, cl = "GridFill")
}
fillGrob.GridPath <- function(x, name = NULL, vp = NULL, ...) {
    grob(path = x$grob, rule = x$rule, name = name, gp = x$gp, vp = vp, cl = "GridFill")
}
grid.fill <- function(...) {
    grid.draw(fillGrob(...))
}

fillStrokeGrob <- function(x, ...) UseMethod("fillStrokeGrob")
fillStrokeGrob.grob <- function(x, rule = c("winding", "evenodd"), name = NULL,
                                gp = gpar(), vp = NULL, ...) {
    grob(path = x, rule = match.arg(rule), name = name, gp = gp, vp = vp, cl = "GridFillStroke")
}
fillStrokeGrob.GridPath <- function(x, name = NULL, vp = NULL, ...) {
    grob(path = x$grob, rule = x$rule, name = name, gp = x$gp, vp = vp, cl = "GridFillStroke")
}
grid.fillStroke <- function(...) {
    grid.draw(fillStrokeGrob(...))
}

.definedGroups <- new.env(hash = TRUE, parent = emptyenv())

groupGrob <- function(src, op = "over", dst = NULL, coords = TRUE,
                      name = NULL, gp = gpar(), vp = NULL) {
    if (!is.grob(src)) stop("Invalid source")
    if (!(is.grob(dst) || is.null(dst))) stop("Invalid destination")
    .opIndex(op)
    gTree(src = src, op = op, dst = dst, coords = coords,
          name = name, gp = gp, vp = vp, cl = "GridGroup")
}

grid.group <- function(src, op = "over", dst = NULL, coords = TRUE,
                       name = NULL, gp = gpar(), vp = NULL) {
    grid.draw(groupGrob(src, op, dst, coords, name, gp, vp))
}

defineGrob <- function(src, op = "over", dst = NULL, coords = TRUE,
                       name = NULL, gp = gpar(), vp = NULL) {
    if (!is.grob(src)) stop("Invalid source")
    if (!(is.grob(dst) || is.null(dst))) stop("Invalid destination")
    .opIndex(op)
    gTree(src = src, op = op, dst = dst, coords = coords,
          name = name, gp = gp, vp = vp, cl = "GridDefine")
}

grid.define <- function(src, op = "over", dst = NULL, coords = TRUE,
                        name = NULL, gp = gpar(), vp = NULL) {
    grid.draw(defineGrob(src, op, dst, coords, name, gp, vp))
}

groupTranslate <- function(dx = 0, dy = 0) {
    translate <- diag(3)
    translate[3L, 1L] <- dx
    translate[3L, 2L] <- dy
    translate
}

groupScale <- function(sx = 1, sy = 1) {
    scale <- diag(3)
    scale[1L, 1L] <- sx
    scale[2L, 2L] <- sy
    scale
}

groupRotate <- function(r = 0, device = TRUE) {
    if (device && !.devUp()) r <- -r
    rotate <- diag(3)
    theta <- r / 180 * pi
    costheta <- cos(theta)
    sintheta <- sin(theta)
    rotate[1L, 1L] <- costheta
    rotate[1L, 2L] <- sintheta
    rotate[2L, 1L] <- -sintheta
    rotate[2L, 2L] <- costheta
    rotate
}

groupShear <- function(sx = 0, sy = 0) {
    shear <- diag(3)
    shear[1L, 2L] <- sy
    shear[2L, 1L] <- sx
    shear
}

groupFlip <- function(flipX = FALSE, flipY = FALSE) {
    flip <- diag(3)
    if (flipX) flip[1L, 1L] <- -1
    if (flipY) flip[2L, 2L] <- -1
    flip
}

defnTranslate <- function(group, inverse = FALSE, device = TRUE) {
    xy <- if (device) group$xy else group$xyin
    if (inverse) groupTranslate(-xy$x, -xy$y) else groupTranslate(xy$x, xy$y)
}

defnScale <- function(group, inverse = FALSE) {
    if (inverse) groupScale(1 / group$wh[1L], 1 / group$wh[2L])
    else groupScale(group$wh[1L], group$wh[2L])
}

defnRotate <- function(group, inverse = FALSE, device = TRUE) {
    if (inverse) groupRotate(-group$r, device) else groupRotate(group$r, device)
}

useTranslate <- function(inverse = FALSE, device = TRUE) {
    cvp <- current.viewport()
    xy <- deviceLoc(
        unit(resolveHJust(cvp$justification, cvp$hjust), "npc"),
        unit(resolveVJust(cvp$justification, cvp$vjust), "npc"),
        valueOnly = TRUE, device = device
    )
    if (inverse) groupTranslate(-xy$x, -xy$y) else groupTranslate(xy$x, xy$y)
}

useScale <- function(inverse = FALSE) {
    wh <- c(
        convertX(unit(1, "npc"), "inches", valueOnly = TRUE),
        convertY(unit(1, "npc"), "inches", valueOnly = TRUE)
    )
    if (inverse) groupScale(1 / wh[1L], 1 / wh[2L]) else groupScale(wh[1L], wh[2L])
}

useRotate <- function(inverse = FALSE, device = TRUE) {
    r <- current.rotation()
    if (inverse) groupRotate(-r, device) else groupRotate(r, device)
}

viewportTranslate <- function(group, device = TRUE) {
    defnTranslate(group, inverse = TRUE, device = device) %*%
        useTranslate(device = device)
}

viewportScale <- function(group, device = TRUE) {
    defnTranslate(group, inverse = TRUE, device = device) %*%
        defnScale(group, inverse = TRUE) %*%
        useScale() %*%
        defnTranslate(group, device = device)
}

viewportRotate <- function(group, device = TRUE) {
    defnTranslate(group, inverse = TRUE, device = device) %*%
        defnRotate(group, inverse = TRUE, device = device) %*%
        useRotate(device = device) %*%
        defnTranslate(group, device = device)
}

viewportTransform <- function(group, shear = groupShear(), flip = groupFlip(), device = TRUE) {
    if (device && !.devUp()) {
        shear[1L, 2L] <- -shear[1L, 2L]
        shear[2L, 1L] <- -shear[2L, 1L]
    }
    defnTranslate(group, inverse = TRUE, device = device) %*%
        defnRotate(group, inverse = TRUE, device = device) %*%
        defnScale(group, inverse = TRUE) %*%
        flip %*%
        useScale() %*%
        shear %*%
        useRotate(device = device) %*%
        useTranslate(device = device)
}

useGrob <- function(group, transform = viewportTransform, name = NULL,
                    gp = gpar(), vp = NULL) {
    if (!is.function(transform)) stop("Invalid transform")
    gTree(group = as.character(group), transform = transform,
          name = name, gp = gp, vp = vp, cl = "GridUse")
}

grid.use <- function(group, transform = viewportTransform, name = NULL,
                     gp = gpar(), vp = NULL) {
    grid.draw(useGrob(group, transform, name, gp, vp))
}

glyphGrob <- function(glyphInfo, x = 0.5, y = 0.5, default.units = "npc",
                      hjust = "centre", vjust = "centre",
                      gp = gpar(), vp = NULL, name = NULL) {
    if (!is.unit(x)) x <- unit(x, default.units)
    if (!is.unit(y)) y <- unit(y, default.units)
    grob(
        glyphInfo = glyphInfo, x = x, y = y,
        hjust = grDevices::glyphJust(hjust), vjust = grDevices::glyphJust(vjust),
        gp = gp, vp = vp, name = name, cl = "glyphgrob"
    )
}

grid.glyph <- function(...) {
    grid.draw(glyphGrob(...))
}

.xsplineIndex <- function(x) {
    if (is.null(x$id) && is.null(x$id.lengths)) {
        list(as.integer(seq_along(x$x)))
    } else {
        if (is.null(x$id)) {
            n <- length(x$id.lengths)
            id <- rep(1L:n, x$id.lengths)
        } else {
            id <- x$id
        }
        split(as.integer(seq_along(x$x)), id)
    }
}

.evalXsplineSegment <- function(p0, p1, p2, p3, s1, s2, nsteps = 12L) {
    f_blend <- function(num, den) {
        p <- 2 * den * den
        u <- num / den
        u2 <- u * u
        u * u2 * (10 - p + (2 * p - 15) * u + (6 - p) * u2)
    }
    g_blend <- function(u, q) {
        u * (q + u * (2 * q + u * (8 - 12 * q + u * (14 * q - 11 + u * (4 - 5 * q)))))
    }
    h_blend <- function(u, q) {
        u * (q + u * (2 * q + u * u * (-2 * q - u * q)))
    }
    if (s1 == 0 && s2 == 0) {
        return(list(x = c(p1[1L], p2[1L]), y = c(p1[2L], p2[2L])))
    }
    ts <- seq(0, 1, length.out = nsteps + 1L)
    k <- 0
    xs <- numeric(length(ts))
    ys <- numeric(length(ts))
    for (idx in seq_along(ts)) {
        t <- ts[idx]
        u <- t + k + 1
        if (s1 < 0) {
            w0 <- h_blend(-t, -s1)
            w2 <- g_blend(t, -s1)
        } else {
            r <- k + 1 + s1
            l <- k + 1 - s1
            w0 <- if (u < r) f_blend(u - r, k - r) else 0
            w2 <- f_blend(u - l, k + 2 - l)
        }
        if (s2 < 0) {
            w1 <- g_blend(1 - t, -s2)
            w3 <- h_blend(t - 1, -s2)
        } else {
            r <- k + 2 + s2
            l <- k + 2 - s2
            w1 <- f_blend(u - r, k + 1 - r)
            w3 <- if (u > l) f_blend(u - l, k + 3 - l) else 0
        }
        wsum <- w0 + w1 + w2 + w3
        xs[idx] <- (w0 * p0[1L] + w1 * p1[1L] + w2 * p2[1L] + w3 * p3[1L]) / wsum
        ys[idx] <- (w0 * p0[2L] + w1 * p1[2L] + w2 * p2[2L] + w3 * p3[2L]) / wsum
    }
    list(x = xs, y = ys)
}

xsplinePoints <- function(x) {
    if (!inherits(x, "xspline")) stop("'x' must be an xspline grob")
    if (!is.null(x$vp)) {
        .pushViewport(x$vp, FALSE)
        on.exit(.popViewport(1L, FALSE), add = TRUE)
    }
    xx <- convertX(x$x, "inches", valueOnly = TRUE)
    yy <- convertY(x$y, "inches", valueOnly = TRUE)
    shapes <- rep(as.numeric(if (is.null(x$shape)) 0 else x$shape), length.out = length(xx))
    open <- isTRUE(if (is.null(x$open)) TRUE else x$open)
    repEnds <- isTRUE(if (is.null(x$repEnds)) TRUE else x$repEnds)
    indices <- .xsplineIndex(x)
    out <- lapply(indices, function(idx) {
        px <- xx[idx]
        py <- yy[idx]
        ps <- pmax(-1, pmin(1, shapes[idx]))
        n <- length(px)
        if (n < 2L) return(list(x = unit(px, "inches"), y = unit(py, "inches")))
        if (open) {
            if (repEnds) {
                px <- c(px[1L], px, px[n])
                py <- c(py[1L], py, py[n])
                ps <- c(ps[1L], ps, ps[n])
            }
            m <- length(px)
            if (m < 4L) return(list(x = unit(px, "inches"), y = unit(py, "inches")))
            rx <- numeric()
            ry <- numeric()
            for (i in seq_len(m - 3L)) {
                seg <- .evalXsplineSegment(
                    c(px[i], py[i]), c(px[i + 1L], py[i + 1L]),
                    c(px[i + 2L], py[i + 2L]), c(px[i + 3L], py[i + 3L]),
                    ps[i + 1L], ps[i + 2L]
                )
                if (length(rx)) {
                    rx <- c(rx, seg$x[-1L])
                    ry <- c(ry, seg$y[-1L])
                } else {
                    rx <- seg$x
                    ry <- seg$y
                }
            }
        } else {
            px <- c(px[n], px, px[1L], px[2L])
            py <- c(py[n], py, py[1L], py[2L])
            ps <- c(ps[n], ps, ps[1L], ps[2L])
            rx <- numeric()
            ry <- numeric()
            for (i in seq_len(n)) {
                seg <- .evalXsplineSegment(
                    c(px[i], py[i]), c(px[i + 1L], py[i + 1L]),
                    c(px[i + 2L], py[i + 2L]), c(px[i + 3L], py[i + 3L]),
                    ps[i + 1L], ps[i + 2L]
                )
                if (length(rx)) {
                    rx <- c(rx, seg$x[-1L])
                    ry <- c(ry, seg$y[-1L])
                } else {
                    rx <- seg$x
                    ry <- seg$y
                }
            }
        }
        list(x = unit(rx, "inches"), y = unit(ry, "inches"))
    })
    if (length(out) == 1L) out[[1L]] else out
}

bezierPoints <- function(x) {
    if (!inherits(x, "beziergrob")) stop("'x' must be a beziergrob")
    if (!is.null(x$vp)) {
        .pushViewport(x$vp, FALSE)
        on.exit(.popViewport(1L, FALSE), add = TRUE)
    }
    xx <- convertX(x$x, "inches", valueOnly = TRUE)
    yy <- convertY(x$y, "inches", valueOnly = TRUE)
    indices <- .xsplineIndex(x)
    t_seq <- seq(0, 1, length.out = 25L)
    omt <- 1 - t_seq
    b0 <- omt^3
    b1 <- 3 * omt^2 * t_seq
    b2 <- 3 * omt * t_seq^2
    b3 <- t_seq^3
    out <- lapply(indices, function(idx) {
        px <- xx[idx]
        py <- yy[idx]
        if (length(px) < 4L) {
            return(list(x = unit(px, "inches"), y = unit(py, "inches")))
        }
        rx <- numeric()
        ry <- numeric()
        i <- 1L
        while (i + 3L <= length(px)) {
            sx <- b0 * px[i] + b1 * px[i + 1L] + b2 * px[i + 2L] + b3 * px[i + 3L]
            sy <- b0 * py[i] + b1 * py[i + 1L] + b2 * py[i + 2L] + b3 * py[i + 3L]
            if (length(rx)) {
                rx <- c(rx, sx[-1L])
                ry <- c(ry, sy[-1L])
            } else {
                rx <- sx
                ry <- sy
            }
            i <- i + 3L
        }
        list(x = unit(rx, "inches"), y = unit(ry, "inches"))
    })
    if (length(out) == 1L) out[[1L]] else out
}

grid.cap <- function() {
    NULL
}

grid.locator <- function(unit = "native") {
    invisible(NULL)
}

grobLabel <- function(grob, gp = gpar(col = grDevices::rgb(1, 0, 0, 0.5),
                                      fill = grDevices::rgb(1, 0, 0, 0.2)), ...) {
    grob(grob = grob, gp = gp, otherArgs = list(...), cl = "groblabel")
}

labelGrob <- function(grob, recurse, curdepth, depth, labelfun, ...) {
    UseMethod("labelGrob")
}

labelGrob.grob <- function(grob, recurse, curdepth, depth, labelfun, ...) {
    if (is.null(depth) || curdepth %in% depth) {
        gTree(children = gList(grob, labelfun(grob, ...)), name = grob$name)
    } else {
        grob
    }
}

labelGrob.gTree <- function(grob, recurse, curdepth, depth, labelfun, ...) {
    if (recurse) {
        newChildren <- do.call(
            "gList",
            lapply(grob$children, labelGrob, recurse, curdepth + 1L, depth, labelfun, ...)
        )
        grob <- setChildren(grob, newChildren)
    }
    if (is.null(depth) || curdepth %in% depth) {
        gTree(children = gList(grob, labelfun(grob, ...)), name = grob$name)
    } else {
        grob
    }
}

showGrob <- function(x = NULL, gPath = NULL, strict = FALSE, grep = FALSE,
                     recurse = TRUE, depth = NULL, labelfun = grobLabel, ...) {
    if (is.null(x)) {
        if (is.null(gPath)) {
            grobs <- .Internal(rportGrid("grobs"))
            grid.newpage(recording = FALSE)
            lapply(grobs, function(y) {
                if (is.grob(y))
                    y <- labelGrob(y, recurse, 1L, depth, labelfun, ...)
                grid.draw(y, recording = FALSE)
            })
        } else {
            grobToLabel <- grid.get(gPath, strict = strict, grep = grep)
            scene <- grid.grab(wrap = TRUE)
            modScene <- setGrob(
                scene, gPath,
                labelGrob(grobToLabel, recurse, 1L, depth, labelfun, ...),
                strict = strict, grep = grep
            )
            grid.newpage(recording = FALSE)
            grid.draw(modScene, recording = FALSE)
        }
    } else {
        grid.newpage()
        grid.draw(x)
        showGrob(NULL, gPath, strict, grep, recurse, depth, labelfun, ...)
    }
    invisible()
}

.is.even <- function(x) x %% 2 == 0
.is.odd <- function(x) !.is.even(x)

grid.strip <- function(label = "whatever", range.full = c(0, 1),
                       range.thumb = c(0.3, 0.6), fill = "#FFBF00",
                       thumb = "#FF8000", vp = NULL) {
    diff.full <- diff(range.full)
    diff.thumb <- diff(range.thumb)
    if (!is.null(vp)) pushViewport(vp)
    grid.rect(gp = gpar(col = NULL, fill = fill))
    grid.rect(
        (range.thumb[1L] - range.full[1L]) / diff.full, 0,
        diff.thumb / diff.full, 1,
        just = c("left", "bottom"),
        gp = gpar(col = NULL, fill = thumb)
    )
    grid.text(as.character(label))
    if (!is.null(vp)) popViewport()
}

grid.panel <- function(x = stats::runif(10), y = stats::runif(10),
                       zrange = c(0, 1), zbin = stats::runif(2),
                       xscale = grDevices::extendrange(x),
                       yscale = grDevices::extendrange(y),
                       axis.left = TRUE, axis.left.label = TRUE,
                       axis.right = FALSE, axis.right.label = TRUE,
                       axis.bottom = TRUE, axis.bottom.label = TRUE,
                       axis.top = FALSE, axis.top.label = TRUE,
                       vp = NULL) {
    if (!is.null(vp)) pushViewport(vp)
    temp.vp <- viewport(layout = grid.layout(2L, 1L, heights = unit(c(1, 1), c("lines", "null"))))
    pushViewport(temp.vp)
    strip.vp <- viewport(layout.pos.row = 1L, layout.pos.col = 1L, xscale = xscale)
    pushViewport(strip.vp)
    grid.strip(range.full = zrange, range.thumb = zbin)
    grid.rect()
    if (axis.top) grid.xaxis(main = FALSE, label = axis.top.label)
    popViewport()
    plot.vp <- viewport(layout.pos.row = 2L, layout.pos.col = 1L, xscale = xscale, yscale = yscale)
    pushViewport(plot.vp)
    grid.grill()
    grid.points(x, y, gp = gpar(col = "blue"))
    grid.rect()
    if (axis.left) grid.yaxis(label = axis.left.label)
    if (axis.right) grid.yaxis(main = FALSE, label = axis.right.label)
    if (axis.bottom) grid.xaxis(label = axis.bottom.label)
    popViewport(2L)
    if (!is.null(vp)) popViewport()
}

grid.multipanel <- function(x = stats::runif(90), y = stats::runif(90),
                            z = stats::runif(90), nplots = 9,
                            nrow = 5, ncol = 2, newpage = TRUE, vp = NULL) {
    if (newpage) grid.newpage()
    if (!is.null(vp)) pushViewport(vp)
    stopifnot(nplots >= 1)
    if ((missing(nrow) || missing(ncol)) && !missing(nplots)) {
        rowcol <- grDevices::n2mfrow(nplots)
        nrow <- rowcol[1L]
        ncol <- rowcol[2L]
    }
    temp.vp <- viewport(layout = grid.layout(nrow, ncol))
    pushViewport(temp.vp)
    xscale <- grDevices::extendrange(x)
    yscale <- grDevices::extendrange(y)
    breaks <- seq.int(min(z), max(z), length.out = nplots + 1L)
    for (i in 1L:nplots) {
        col <- (i - 1L) %% ncol + 1L
        row <- (i - 1L) %/% ncol + 1L
        panel.vp <- viewport(layout.pos.row = row, layout.pos.col = col)
        panelx <- x[z >= breaks[i] & z <= breaks[i + 1L]]
        panely <- y[z >= breaks[i] & z <= breaks[i + 1L]]
        grid.panel(
            panelx, panely, range(z), c(breaks[i], breaks[i + 1L]),
            xscale, yscale,
            axis.left = (col == 1L),
            axis.right = (col == ncol || i == nplots),
            axis.bottom = (row == nrow),
            axis.top = (row == 1L),
            axis.left.label = .is.even(row),
            axis.right.label = .is.odd(row),
            axis.bottom.label = .is.even(col),
            axis.top.label = .is.odd(col),
            vp = panel.vp
        )
    }
    grid.text("Compression Ratio", unit(0.5, "npc"), unit(-4, "lines"),
              gp = gpar(fontsize = 20), just = "center", rot = 0)
    grid.text("NOx (micrograms/J)", unit(-4, "lines"), unit(0.5, "npc"),
              gp = gpar(fontsize = 20), just = "centre", rot = 90)
    popViewport()
    if (!is.null(vp)) popViewport()
}

grid.plot.and.legend <- function() {
    grid.newpage()
    top.vp <- viewport(width = 0.8, height = 0.8)
    pushViewport(top.vp)
    x <- stats::runif(10)
    y1 <- stats::runif(10)
    y2 <- stats::runif(10)
    pch <- 1L:3
    labels <- c("Girls", "Boys", "Other")
    lf <- frameGrob()
    plot <- gTree(children = gList(
        rectGrob(), pointsGrob(x, y1, pch = 1),
        pointsGrob(x, y2, pch = 2), xaxisGrob(), yaxisGrob()
    ))
    lf <- packGrob(lf, plot)
    lf <- packGrob(lf, grid.legend(labels, pch = pch, draw = FALSE),
                   height = unit(1, "null"), side = "right")
    grid.draw(lf)
}

layout.torture <- function() {
    top.vp <- viewport(y = 0, height = unit(1, "npc") - unit(1.5, "lines"),
                       just = c("centre", "bottom"))
    do.label <- function(label) {
        grid.rect(y = 1, height = unit(1.5, "lines"), just = c("center", "top"))
        grid.text(label, y = unit(1, "npc") - unit(1, "lines"), gp = gpar(font = 2))
    }
    grid.show.layout(grid.layout(3L, 2L), vp = top.vp)
    do.label("All dimensions relative -- no respect")
    grid.show.layout(grid.layout(3L, 2L, respect = TRUE), vp = top.vp)
    do.label("All dimensions relative -- full respect")
    grid.show.layout(grid.layout(3L, 2L, respect = matrix(c(1, 0, 0, 0, 0, 0), 3L, 2L, TRUE)),
                     vp = top.vp)
    do.label("All dimensions relative -- only top-left cell respected")
    grid.show.layout(grid.layout(3L, 2L, respect = matrix(c(1, 0, 0, 0, 0, 1), 3L, 2L, TRUE)),
                     vp = top.vp)
    do.label("All relative -- top-left, bottom-right respected")
    grid.show.layout(grid.layout(2L, 3L,
                                 widths = unit(c(2, 4, 1), c("null", "cm", "null")),
                                 heights = unit(c(6, 4), c("cm", "null"))),
                     vp = top.vp)
    do.label("Absolute and relative -- no respect")
    grid.show.layout(grid.layout(2L, 3L,
                                 widths = unit(c(2, 4, 1), c("null", "cm", "null")),
                                 heights = unit(c(6, 4), c("cm", "null")),
                                 respect = TRUE),
                     vp = top.vp)
    do.label("Absolute and relative -- full respect")
    grid.show.layout(grid.layout(2L, 3L,
                                 widths = unit(c(2, 4, 1), c("null", "cm", "null")),
                                 heights = unit(c(6, 4), c("cm", "null")),
                                 respect = matrix(c(0, 0, 0, 0, 0, 1), 2L, 3L, TRUE)),
                     vp = top.vp)
    do.label("Absolute and relative -- bottom-right respected")
}
