#  File src/library/grid/R/primitives.R
#  Part of the R package, https://www.R-project.org
#
#  Copyright (C) 1995-2024 The R Core Team
#
#  This program is free software; you can redistribute it and/or modify
#  it under the terms of the GNU General Public License as published by
#  the Free Software Foundation; either version 2 of the License, or
#  (at your option) any later version.
#
#  This program is distributed in the hope that it will be useful,
#  but WITHOUT ANY WARRANTY; without even the implied warranty of
#  MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
#  GNU General Public License for more details.
#
#  A copy of the GNU General Public License is available at
#  https://www.R-project.org/Licenses/

rectGrob <- function(x=unit(0.5, "npc"), y=unit(0.5, "npc"),
                     width=unit(1, "npc"), height=unit(1, "npc"),
                     just="centre", hjust=NULL, vjust=NULL,
                     default.units="npc",
                     name=NULL, gp=gpar(), vp=NULL) {
  if (!is.unit(x))
    x <- unit(x, default.units)
  if (!is.unit(y))
    y <- unit(y, default.units)
  if (!is.unit(width))
    width <- unit(width, default.units)
  if (!is.unit(height))
    height <- unit(height, default.units)
  grob(x=x, y=y, width=width, height=height, just=just,
       hjust=hjust, vjust=vjust,
       name=name, gp=gp, vp=vp, cl="rect")
}

grid.rect <- function(x=unit(0.5, "npc"), y=unit(0.5, "npc"),
                      width=unit(1, "npc"), height=unit(1, "npc"),
                      just="centre", hjust=NULL, vjust=NULL,
                      default.units="npc",
                      name=NULL, gp=gpar(), draw=TRUE, vp=NULL) {
  rg <- rectGrob(x=x, y=y, width=width, height=height, just=just,
                 hjust=hjust, vjust=vjust,
                 default.units=default.units,
                 name=name, gp=gp, vp=vp)
  if (draw)
    grid.draw(rg)
  invisible(rg)
}

textGrob <- function(label, x=unit(0.5, "npc"), y=unit(0.5, "npc"),
                     just="centre", hjust=NULL, vjust=NULL,
                     rot=0, check.overlap=FALSE,
                     default.units="npc",
                     name=NULL, gp=gpar(), vp=NULL) {
  if (!is.unit(x))
    x <- unit(x, default.units)
  if (!is.unit(y))
    y <- unit(y, default.units)
  grob(label=label, x=x, y=y, just=just, hjust=hjust, vjust=vjust,
       rot=rot, check.overlap=check.overlap,
       name=name, gp=gp, vp=vp, cl="text")
}

grid.text <- function(label, x=unit(0.5, "npc"), y=unit(0.5, "npc"),
                      just="centre", hjust=NULL, vjust=NULL,
                      rot=0, check.overlap=FALSE,
                      default.units="npc",
                      name=NULL, gp=gpar(), draw=TRUE, vp=NULL) {
  tg <- textGrob(label=label, x=x, y=y, just=just,
                 hjust=hjust, vjust=vjust, rot=rot,
                 check.overlap=check.overlap,
                 default.units=default.units,
                 name=name, gp=gp, vp=vp)
  if (draw)
    grid.draw(tg)
  invisible(tg)
}

circleGrob <- function(x=0.5, y=0.5, r=0.5,
                       default.units="npc",
                       name=NULL, gp=gpar(), vp=NULL) {
  if (!is.unit(x))
    x <- unit(x, default.units)
  if (!is.unit(y))
    y <- unit(y, default.units)
  if (!is.unit(r))
    r <- unit(r, default.units)
  grob(x=x, y=y, r=r, name=name, gp=gp, vp=vp, cl="circle")
}

grid.circle <- function(x=0.5, y=0.5, r=0.5,
                        default.units="npc",
                        name=NULL, gp=gpar(), draw=TRUE, vp=NULL) {
  cg <- circleGrob(x=x, y=y, r=r,
                   default.units=default.units,
                   name=name, gp=gp, vp=vp)
  if (draw)
    grid.draw(cg)
  invisible(cg)
}

nullGrob <- function(x = unit(0.5, "npc"), y = unit(0.5, "npc"),
                     default.units = "npc", name = NULL, vp = NULL) {
  if (!is.unit(x)) x <- unit(x, default.units)
  if (!is.unit(y)) y <- unit(y, default.units)
  grob(x = x, y = y, name = name, vp = vp, cl = "null")
}

grid.null <- function(...) {
  ng <- nullGrob(...)
  grid.draw(ng)
  invisible(ng)
}

linesGrob <- function(x = unit(c(0, 1), "npc"), y = unit(c(0, 1), "npc"),
                      default.units = "npc", arrow = NULL,
                      name = NULL, gp = gpar(), vp = NULL) {
  if (!is.unit(x)) x <- unit(x, default.units)
  if (!is.unit(y)) y <- unit(y, default.units)
  grob(x = x, y = y, arrow = arrow, name = name, gp = gp, vp = vp, cl = "lines")
}

grid.lines <- function(x = unit(c(0, 1), "npc"), y = unit(c(0, 1), "npc"),
                       default.units = "npc", arrow = NULL,
                       name = NULL, gp = gpar(), draw = TRUE, vp = NULL) {
  lg <- linesGrob(x = x, y = y, default.units = default.units,
                  arrow = arrow, name = name, gp = gp, vp = vp)
  if (draw) grid.draw(lg)
  invisible(lg)
}

polylineGrob <- function(x = unit(c(0, 1), "npc"), y = unit(c(0, 1), "npc"),
                         id = NULL, id.lengths = NULL,
                         default.units = "npc", arrow = NULL,
                         name = NULL, gp = gpar(), vp = NULL) {
  if (!is.unit(x)) x <- unit(x, default.units)
  if (!is.unit(y)) y <- unit(y, default.units)
  grob(x = x, y = y, id = id, id.lengths = id.lengths, arrow = arrow,
       name = name, gp = gp, vp = vp, cl = "polyline")
}

grid.polyline <- function(x = unit(c(0, 1), "npc"), y = unit(c(0, 1), "npc"),
                          id = NULL, id.lengths = NULL,
                          default.units = "npc", arrow = NULL,
                          name = NULL, gp = gpar(), draw = TRUE, vp = NULL) {
  pg <- polylineGrob(x = x, y = y, id = id, id.lengths = id.lengths,
                     default.units = default.units, arrow = arrow,
                     name = name, gp = gp, vp = vp)
  if (draw) grid.draw(pg)
  invisible(pg)
}

segmentsGrob <- function(x0 = unit(0, "npc"), y0 = unit(0, "npc"),
                         x1 = unit(1, "npc"), y1 = unit(1, "npc"),
                         default.units = "npc", arrow = NULL,
                         name = NULL, gp = gpar(), vp = NULL) {
  if (!is.unit(x0)) x0 <- unit(x0, default.units)
  if (!is.unit(y0)) y0 <- unit(y0, default.units)
  if (!is.unit(x1)) x1 <- unit(x1, default.units)
  if (!is.unit(y1)) y1 <- unit(y1, default.units)
  grob(x0 = x0, y0 = y0, x1 = x1, y1 = y1, arrow = arrow,
       name = name, gp = gp, vp = vp, cl = "segments")
}

grid.segments <- function(x0 = unit(0, "npc"), y0 = unit(0, "npc"),
                          x1 = unit(1, "npc"), y1 = unit(1, "npc"),
                          default.units = "npc", arrow = NULL,
                          name = NULL, gp = gpar(), draw = TRUE, vp = NULL) {
  sg <- segmentsGrob(x0 = x0, y0 = y0, x1 = x1, y1 = y1,
                     default.units = default.units, arrow = arrow,
                     name = name, gp = gp, vp = vp)
  if (draw) grid.draw(sg)
  invisible(sg)
}

polygonGrob <- function(x = c(0, 0.5, 1, 0.5), y = c(0.5, 1, 0.5, 0),
                        id = NULL, id.lengths = NULL,
                        default.units = "npc",
                        name = NULL, gp = gpar(), vp = NULL) {
  if (!is.unit(x)) x <- unit(x, default.units)
  if (!is.unit(y)) y <- unit(y, default.units)
  grob(x = x, y = y, id = id, id.lengths = id.lengths,
       name = name, gp = gp, vp = vp, cl = "polygon")
}

grid.polygon <- function(x = c(0, 0.5, 1, 0.5), y = c(0.5, 1, 0.5, 0),
                         id = NULL, id.lengths = NULL,
                         default.units = "npc",
                         name = NULL, gp = gpar(), draw = TRUE, vp = NULL) {
  pg <- polygonGrob(x = x, y = y, id = id, id.lengths = id.lengths,
                    default.units = default.units, name = name, gp = gp, vp = vp)
  if (draw) grid.draw(pg)
  invisible(pg)
}

pathGrob <- function(x, y, id = NULL, id.lengths = NULL,
                     pathId = NULL, pathId.lengths = NULL,
                     rule = "winding", default.units = "npc",
                     name = NULL, gp = gpar(), vp = NULL) {
  if (!is.unit(x)) x <- unit(x, default.units)
  if (!is.unit(y)) y <- unit(y, default.units)
  grob(x = x, y = y, id = id, id.lengths = id.lengths,
       pathId = pathId, pathId.lengths = pathId.lengths,
       rule = match.arg(rule, c("winding", "evenodd")),
       name = name, gp = gp, vp = vp, cl = "path")
}

grid.path <- function(..., draw = TRUE) {
  pg <- pathGrob(...)
  if (draw) grid.draw(pg)
  invisible(pg)
}

pointsGrob <- function(x = stats::runif(10), y = stats::runif(10),
                       pch = 1, size = unit(1, "char"),
                       default.units = "native",
                       name = NULL, gp = gpar(), vp = NULL) {
  if (!is.unit(x)) x <- unit(x, default.units)
  if (!is.unit(y)) y <- unit(y, default.units)
  if (!is.unit(size)) size <- unit(size, "char")
  grob(x = x, y = y, pch = pch, size = size,
       name = name, gp = gp, vp = vp, cl = "points")
}

grid.points <- function(x = stats::runif(10), y = stats::runif(10),
                        pch = 1, size = unit(1, "char"),
                        default.units = "native",
                        name = NULL, gp = gpar(), draw = TRUE, vp = NULL) {
  pg <- pointsGrob(x = x, y = y, pch = pch, size = size,
                   default.units = default.units, name = name, gp = gp, vp = vp)
  if (draw) grid.draw(pg)
  invisible(pg)
}

roundrectGrob <- function(x = 0.5, y = 0.5, width = 1, height = 1,
                          default.units = "npc",
                          r = unit(0.1, "snpc"),
                          just = "centre", hjust = NULL, vjust = NULL,
                          name = NULL, gp = gpar(), vp = NULL) {
  if (!is.unit(x)) x <- unit(x, default.units)
  if (!is.unit(y)) y <- unit(y, default.units)
  if (!is.unit(width)) width <- unit(width, default.units)
  if (!is.unit(height)) height <- unit(height, default.units)
  if (!is.unit(r)) r <- unit(r, default.units)
  grob(x = x, y = y, width = width, height = height, r = r,
       just = just, hjust = hjust, vjust = vjust,
       name = name, gp = gp, vp = vp, cl = "roundrect")
}

grid.roundrect <- function(..., draw = TRUE) {
  rg <- roundrectGrob(...)
  if (draw) grid.draw(rg)
  invisible(rg)
}

moveToGrob <- function(x = 0, y = 0, default.units = "npc", name = NULL, vp = NULL) {
  if (!is.unit(x)) x <- unit(x, default.units)
  if (!is.unit(y)) y <- unit(y, default.units)
  grob(x = x, y = y, name = name, vp = vp, cl = "move.to")
}

grid.move.to <- function(x = 0, y = 0, default.units = "npc", name = NULL, draw = TRUE, vp = NULL) {
  mg <- moveToGrob(x = x, y = y, default.units = default.units, name = name, vp = vp)
  if (draw) grid.draw(mg)
  invisible(mg)
}

lineToGrob <- function(x = 1, y = 1, default.units = "npc", arrow = NULL,
                       name = NULL, gp = gpar(), vp = NULL) {
  if (!is.unit(x)) x <- unit(x, default.units)
  if (!is.unit(y)) y <- unit(y, default.units)
  grob(x = x, y = y, arrow = arrow, name = name, gp = gp, vp = vp, cl = "line.to")
}

grid.line.to <- function(x = 1, y = 1, default.units = "npc", arrow = NULL,
                         name = NULL, gp = gpar(), draw = TRUE, vp = NULL) {
  lg <- lineToGrob(x = x, y = y, default.units = default.units,
                   arrow = arrow, name = name, gp = gp, vp = vp)
  if (draw) grid.draw(lg)
  invisible(lg)
}

clipGrob <- function(x = unit(0.5, "npc"), y = unit(0.5, "npc"),
                     width = unit(1, "npc"), height = unit(1, "npc"),
                     just = "centre", hjust = NULL, vjust = NULL,
                     default.units = "npc", name = NULL, vp = NULL) {
  if (!is.unit(x)) x <- unit(x, default.units)
  if (!is.unit(y)) y <- unit(y, default.units)
  if (!is.unit(width)) width <- unit(width, default.units)
  if (!is.unit(height)) height <- unit(height, default.units)
  grob(x = x, y = y, width = width, height = height,
       just = just, hjust = hjust, vjust = vjust,
       name = name, vp = vp, cl = "clip")
}

grid.clip <- function(..., draw = TRUE) {
  cg <- clipGrob(...)
  if (draw) grid.draw(cg)
  invisible(cg)
}

arrowsGrob <- function(x = c(0.25, 0.75), y = c(0.25, 0.75),
                       default.units = "npc",
                       angle = 30, length = unit(0.25, "inches"),
                       ends = "both", type = "open",
                       name = NULL, gp = gpar(), vp = NULL) {
  linesGrob(x = x, y = y, default.units = default.units,
            arrow = arrow(angle = angle, length = length, ends = ends, type = type),
            name = name, gp = gp, vp = vp)
}

grid.arrows <- function(..., draw = TRUE) {
  ag <- arrowsGrob(...)
  if (draw) grid.draw(ag)
  invisible(ag)
}

bezierGrob <- function(x = c(0, 0.5, 1, 0.5), y = c(0.5, 1, 0.5, 0),
                       id = NULL, id.lengths = NULL,
                       default.units = "npc", arrow = NULL,
                       name = NULL, gp = gpar(), vp = NULL) {
  if (!is.unit(x)) x <- unit(x, default.units)
  if (!is.unit(y)) y <- unit(y, default.units)
  grob(x = x, y = y, id = id, id.lengths = id.lengths, arrow = arrow,
       name = name, gp = gp, vp = vp, cl = c("beziergrob", "lines"))
}

grid.bezier <- function(..., draw = TRUE) {
  bg <- bezierGrob(...)
  if (draw) grid.draw(bg)
  invisible(bg)
}

curveGrob <- function(x1, y1, x2, y2, default.units = "npc",
                      curvature = 1, angle = 90, ncp = 1, shape = 0.5,
                      square = TRUE, squareShape = 1, inflect = FALSE,
                      arrow = NULL, open = TRUE, debug = FALSE,
                      name = NULL, gp = gpar(), vp = NULL) {
  if (!is.unit(x1)) x1 <- unit(x1, default.units)
  if (!is.unit(y1)) y1 <- unit(y1, default.units)
  if (!is.unit(x2)) x2 <- unit(x2, default.units)
  if (!is.unit(y2)) y2 <- unit(y2, default.units)
  grob(x0 = x1, y0 = y1, x1 = x2, y1 = y2, curvature = curvature,
       angle = angle, ncp = ncp, shape = shape, square = square,
       squareShape = squareShape, inflect = inflect, arrow = arrow,
       open = open, debug = debug, name = name, gp = gp, vp = vp,
       cl = c("curve", "segments"))
}

grid.curve <- function(..., draw = TRUE) {
  cg <- curveGrob(...)
  if (draw) grid.draw(cg)
  invisible(cg)
}

xsplineGrob <- function(x = c(0, 0.5, 1, 0.5), y = c(0.5, 1, 0.5, 0),
                        id = NULL, id.lengths = NULL, default.units = "npc",
                        shape = 0, open = TRUE, arrow = NULL, repEnds = TRUE,
                        name = NULL, gp = gpar(), vp = NULL) {
  if (!is.unit(x)) x <- unit(x, default.units)
  if (!is.unit(y)) y <- unit(y, default.units)
  grob(x = x, y = y, id = id, id.lengths = id.lengths, shape = shape,
       open = open, arrow = arrow, repEnds = repEnds,
       name = name, gp = gp, vp = vp,
       cl = c("xspline", if (isTRUE(open)) "lines" else "polygon"))
}

grid.xspline <- function(..., draw = TRUE) {
  xg <- xsplineGrob(...)
  if (draw) grid.draw(xg)
  invisible(xg)
}

rasterGrob <- function(image, x = unit(0.5, "npc"), y = unit(0.5, "npc"),
                       width = NULL, height = NULL,
                       just = "centre", hjust = NULL, vjust = NULL,
                       interpolate = TRUE, default.units = "npc",
                       name = NULL, gp = gpar(), vp = NULL) {
  if (!is.unit(x)) x <- unit(x, default.units)
  if (!is.unit(y)) y <- unit(y, default.units)
  if (!is.null(width) && !is.unit(width)) width <- unit(width, default.units)
  if (!is.null(height) && !is.unit(height)) height <- unit(height, default.units)
  grob(raster = grDevices::as.raster(image), x = x, y = y,
       width = if (is.null(width)) unit(1, "npc") else width,
       height = if (is.null(height)) unit(1, "npc") else height,
       just = just, hjust = hjust, vjust = vjust,
       interpolate = interpolate, name = name, gp = gp, vp = vp,
       cl = c("rastergrob", "rect"))
}

grid.raster <- function(..., draw = TRUE) {
  rg <- rasterGrob(...)
  if (draw) grid.draw(rg)
  invisible(rg)
}

functionGrob <- function(f, range = "x", n = 101,
                         name = NULL, gp = gpar(), vp = NULL) {
  grob(f = f, range = range, n = n, name = name, gp = gp, vp = vp,
       cl = c("functiongrob", "null"))
}

grid.function <- function(..., draw = TRUE) {
  fg <- functionGrob(...)
  if (draw) grid.draw(fg)
  invisible(fg)
}

recordGrob <- function(expr, list, name = NULL, gp = NULL, vp = NULL) {
  grob(expr = substitute(expr), list = list, name = name, gp = gp, vp = vp,
       cl = c("recordedGrob", "null"))
}

grid.record <- function(expr, list, name = NULL, gp = NULL, vp = NULL, draw = TRUE) {
  rg <- grob(expr = substitute(expr), list = list, name = name, gp = gp, vp = vp,
             cl = c("recordedGrob", "null"))
  if (draw) eval(rg$expr, envir = list2env(list, parent = parent.frame()))
  invisible(rg)
}

delayGrob <- function(expr, list, name = NULL, gp = NULL, vp = NULL)
  recordGrob(expr, list, name = name, gp = gp, vp = vp)

grid.delay <- grid.record

grid.grob <- function(list.struct, cl = NULL, draw = TRUE) {
  g <- do.call(grob, c(list.struct, list(cl = cl)))
  if (draw) grid.draw(g)
  invisible(g)
}

grid.copy <- function(grob) grob

grid.collection <- function(..., gp = NULL, draw = TRUE, vp = NULL) {
  gt <- gTree(children = gList(...), gp = gp, vp = vp)
  if (draw) grid.draw(gt)
  invisible(gt)
}

grid.abline <- function(intercept = 0, slope = 1, range = c(0, 1),
                        units = "native", gp = gpar(), draw = TRUE, ...) {
  x <- range
  y <- intercept + slope * x
  lg <- linesGrob(x = unit(x, units), y = unit(y, units), gp = gp, ...)
  if (draw) grid.draw(lg)
  invisible(lg)
}

grid.grill <- function(h = unit(seq(0.25, 0.75, 0.25), "npc"),
                       v = unit(seq(0.25, 0.75, 0.25), "npc"),
                       default.units = "npc",
                       gp = gpar(col = "grey"), vp = NULL) {
  if (!is.unit(h)) h <- unit(h, default.units)
  if (!is.unit(v)) v <- unit(v, default.units)
  if (!is.null(vp)) { pushViewport(vp); on.exit(popViewport()) }
  if (length(h))
    grid.segments(x0 = unit(0, "npc"), x1 = unit(1, "npc"), y0 = h, y1 = h, gp = gp)
  if (length(v))
    grid.segments(x0 = v, x1 = v, y0 = unit(0, "npc"), y1 = unit(1, "npc"), gp = gp)
  invisible(NULL)
}

xaxisGrob <- function(at = NULL, label = TRUE, main = TRUE,
                      edits = NULL, name = NULL, gp = gpar(), vp = NULL) {
  if (is.null(at)) at <- grid.pretty(c(0, 1))
  y0 <- if (isTRUE(main)) unit(0, "npc") else unit(1, "npc")
  tick <- if (isTRUE(main)) unit(-0.5, "lines") else unit(0.5, "lines")
  lab_y <- if (isTRUE(main)) unit(-1.5, "lines") else unit(1.5, "lines")
  kids <- gList(
    linesGrob(x = unit(c(0, 1), "npc"), y = unit.c(y0, y0), name = "major", gp = gp),
    segmentsGrob(x0 = unit(at, "native"), x1 = unit(at, "native"),
                 y0 = y0, y1 = tick, name = "ticks", gp = gp)
  )
  if (!isFALSE(label)) {
    lbl <- if (isTRUE(label)) as.character(at) else as.character(label)
    kids <- gList(kids[[1L]], kids[[2L]],
                  textGrob(lbl, x = unit(at, "native"), y = lab_y, name = "labels", gp = gp))
  }
  gTree(at = at, label = label, main = main, edits = edits,
        name = name, vp = vp, children = kids, cl = "xaxis")
}

grid.xaxis <- function(..., draw = TRUE) {
  xg <- xaxisGrob(...)
  if (draw) grid.draw(xg)
  invisible(xg)
}

yaxisGrob <- function(at = NULL, label = TRUE, main = TRUE,
                      edits = NULL, name = NULL, gp = gpar(), vp = NULL) {
  if (is.null(at)) at <- grid.pretty(c(0, 1))
  x0 <- if (isTRUE(main)) unit(0, "npc") else unit(1, "npc")
  tick <- if (isTRUE(main)) unit(-0.5, "lines") else unit(0.5, "lines")
  lab_x <- if (isTRUE(main)) unit(-1.5, "lines") else unit(1.5, "lines")
  kids <- gList(
    linesGrob(x = unit.c(x0, x0), y = unit(c(0, 1), "npc"), name = "major", gp = gp),
    segmentsGrob(x0 = x0, x1 = tick,
                 y0 = unit(at, "native"), y1 = unit(at, "native"), name = "ticks", gp = gp)
  )
  if (!isFALSE(label)) {
    lbl <- if (isTRUE(label)) as.character(at) else as.character(label)
    kids <- gList(kids[[1L]], kids[[2L]],
                  textGrob(lbl, x = lab_x, y = unit(at, "native"), name = "labels", gp = gp))
  }
  gTree(at = at, label = label, main = main, edits = edits,
        name = name, vp = vp, children = kids, cl = "yaxis")
}

grid.yaxis <- function(..., draw = TRUE) {
  yg <- yaxisGrob(...)
  if (draw) grid.draw(yg)
  invisible(yg)
}

frameGrob <- function(layout = NULL, name = NULL, gp = NULL, vp = NULL) {
  gTree(framevp = viewport(layout = layout), name = name, gp = gp, vp = vp, cl = "frame")
}

grid.frame <- function(layout = NULL, name = NULL, gp = NULL, vp = NULL, draw = TRUE) {
  fg <- frameGrob(layout = layout, name = name, gp = gp, vp = vp)
  if (draw) grid.draw(fg)
  invisible(fg)
}

placeGrob <- function(frame, grob, row = NULL, col = NULL) {
  if (!inherits(frame, "frame")) stop("invalid 'frame'")
  if (!is.grob(grob)) stop("invalid 'grob'")
  if (!is.null(row) || !is.null(col)) {
    grob$vp <- viewport(layout.pos.row = row, layout.pos.col = col)
  }
  addGrob(frame, grob)
}

grid.place <- function(gPath, grob, row = NULL, col = NULL, redraw = TRUE) {
  fg <- grid.get(gPath)
  if (is.null(fg)) stop("frame not found")
  fg <- placeGrob(fg, grob, row = row, col = col)
  if (redraw) grid.draw(fg)
  invisible(fg)
}

packGrob <- function(frame, grob, side = NULL, row = NULL, col = NULL,
                     border = NULL, width = NULL, height = NULL,
                     force.width = FALSE, force.height = FALSE, dynamic = FALSE) {
  placeGrob(frame, grob, row = row, col = col)
}

grid.pack <- function(gPath, grob, redraw = TRUE, ...) {
  fg <- grid.get(gPath)
  if (is.null(fg)) stop("frame not found")
  fg <- packGrob(fg, grob, ...)
  if (redraw) grid.draw(fg)
  invisible(fg)
}

legendGrob <- function(labels, nrow = length(labels), ncol = 1L,
                       pch = NULL, hgap = unit(1, "lines"), vgap = unit(1, "lines"),
                       default.units = "lines", vp = NULL, gp = gpar()) {
  n <- length(labels)
  kids <- lapply(seq_len(n), function(i) {
    textGrob(labels[i], x = unit(0.5, "npc"),
             y = unit(1 - (i - 0.5) / max(1L, n), "npc"), gp = gp)
  })
  gTree(children = do.call(gList, kids), vp = vp, cl = "legend")
}

grid.legend <- function(..., draw = TRUE) {
  lg <- legendGrob(...)
  if (draw) grid.draw(lg)
  invisible(lg)
}
