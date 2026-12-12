grid.layout <- function(nrow = 1, ncol = 1,
                        widths = unit(rep(1, ncol), "null"),
                        heights = unit(rep(1, nrow), "null"), respect = FALSE) {
    if (nrow < 1 || ncol < 1 || !is.unit(widths) || !is.unit(heights) ||
        length(widths) != ncol || length(heights) != nrow)
        stop("invalid grid layout")
    if (is.matrix(respect)) {
        if (NROW(respect) != nrow || NCOL(respect) != ncol)
            stop("invalid 'respect' matrix")
    } else if (length(respect) != 1L) stop("invalid 'respect' argument")
    structure(list(widths = widths, heights = heights, respect = as.numeric(respect)), class = "layout")
}

viewport <- function(x = .5, y = .5, width = 1, height = 1, default.units = "npc",
                     just = "centre", gp = gpar(), clip = "inherit", angle = 0,
                     layout = NULL, layout.pos.row = NULL,
                     layout.pos.col = NULL, name = NULL) {
    if (!is.gpar(gp)) stop("invalid viewport 'gp' value")
    if (length(setdiff(names(gp), c("fontsize", "cex"))))
        stop("unsupported viewport graphical parameter")
    if (!is.logical(clip))
        clip <- switch(as.character(clip), on = TRUE, off = NA, inherit = FALSE,
                       stop("invalid 'clip' value"))
    if (length(clip) != 1L) stop("invalid 'clip' value")
    if (!is.numeric(angle) || length(angle) != 1L || !is.finite(angle))
        stop("invalid 'angle' in viewport")
    if (!is.null(layout) && !inherits(layout, "layout")) stop("invalid grid layout")
    structure(list(x = unit(x, default.units), y = unit(y, default.units),
                   width = unit(width, default.units), height = unit(height, default.units),
                   hjust = resolveHJust(just, NULL), vjust = resolveVJust(just, NULL),
                   gp = gp, clip = clip, angle = angle, layout = layout,
                   row = layout.pos.row, col = layout.pos.col, name = name),
              class = "viewport")
}

.pushViewport <- function(vp, record) {
    if (!inherits(vp, "viewport")) stop("invalid viewport")
    push <- function(warned) {
        font <- .Internal(rportGrid("font"))
        .Internal(rportGrid("push", vp$name, warned, .resolveUnit(vp$x), .resolveUnit(vp$y),
                            .resolveUnit(vp$width), .resolveUnit(vp$height), vp$hjust, vp$vjust,
                            vp$row, vp$col, .resolveUnit(vp$layout$widths), .resolveUnit(vp$layout$heights),
                            vp$layout$respect, .param(vp$gp, "fontsize", font[1L]),
                            font[2L] * .param(vp$gp, "cex", 1), .param(vp, "angle", 0),
                            .param(vp, "clip", FALSE)))
    }
    if (identical(push(0L), FALSE)) {
        warning(simpleWarning("cannot clip to rotated viewport",
                              call = quote(grid.Call.graphics(C_setviewport, vp, TRUE))))
        push(1L)
    }
    if (record) .Internal(rportGrid("record", "push", vp))
    invisible(NULL)
}

current.rotation <- function() .Internal(rportGrid("rotation"))
current.transform <- function() matrix(.Internal(rportGrid("transform")), 3L, 3L)

.deviceUnit <- function(x, y, device) {
    is.unit(x) && length(x) > 0L && is.unit(y) && length(y) > 0L &&
        is.logical(device) && length(device) == 1L && !is.na(device)
}
deviceLoc <- function(x, y, valueOnly = FALSE, device = FALSE) {
    if (!.deviceUnit(x, y, device)) stop("'x' and 'y' must be units and 'device' must be logical")
    p <- .Internal(rportGrid("location", convertX(x, "inches", TRUE),
                             convertY(y, "inches", TRUE), as.integer(device)))
    if (valueOnly) return(list(x = p[[1L]], y = p[[2L]]))
    units <- if (device) "native" else "inches"
    list(x = unit(p[[1L]], units), y = unit(p[[2L]], units))
}
deviceDim <- function(w, h, valueOnly = FALSE, device = FALSE) {
    if (!.deviceUnit(w, h, device)) stop("'w' and 'h' must be units and 'device' must be logical")
    p <- .Internal(rportGrid("dimension", convertWidth(w, "inches", TRUE),
                             convertHeight(h, "inches", TRUE), as.integer(device)))
    if (valueOnly) return(list(w = p[[1L]], h = p[[2L]]))
    units <- if (device) "native" else "inches"
    list(w = unit(p[[1L]], units), h = unit(p[[2L]], units))
}

.popViewport <- function(n, record) {
    .Internal(rportGrid("pop", n))
    if (record) .Internal(rportGrid("record", "pop", n))
    invisible(NULL)
}

pushViewport <- function(..., recording = TRUE) {
    # GNU records public viewport changes on the graphics device even
    # when recording on grid's own display list is disabled. Internal
    # grob and replay calls use .pushViewport directly to avoid duplicates.
    for (vp in list(...)) .pushViewport(vp, TRUE)
    invisible(NULL)
}

popViewport <- function(n = 1, recording = TRUE) .popViewport(n, TRUE)

vpPath <- function(...) {
    parts <- c(...)
    if (!is.character(parts) || !length(parts) || anyNA(parts) || any(!nzchar(parts)))
        stop("invalid viewport path")
    parts <- unlist(strsplit(parts, "::", fixed = TRUE), use.names = FALSE)
    n <- length(parts)
    if (!n || any(!nzchar(parts))) stop("invalid viewport path")
    path <- if (n > 1L) paste(parts[-n], collapse = "::") else NULL
    structure(list(path = path, name = parts[n], n = n), class = c("vpPath", "path"))
}

.viewportName <- function(name) {
    if (inherits(name, "vpPath"))
        name <- paste(c(name$path, name$name), collapse = "::")
    if (!is.character(name) || length(name) != 1L || is.na(name) || !nzchar(name))
        stop("invalid viewport path")
    name
}

.moveViewport <- function(kind, arg, record) {
    if (kind == "up") {
        result <- .Internal(rportGrid("up", arg))
    } else {
        if (kind == "seek") .Internal(rportGrid("up", 0L))
        result <- .Internal(rportGrid("down", arg[[1L]], arg[[2L]], 0L))
        if (identical(result, FALSE)) {
            call <- if (grepl("::", arg[[1L]], fixed = TRUE))
                quote(grid.Call.graphics(C_downvppath, name$path, name$name, strict))
            else quote(grid.Call.graphics(C_downviewport, name$name, strict))
            warning(simpleWarning("cannot clip to rotated viewport", call = call))
            result <- .Internal(rportGrid("down", arg[[1L]], arg[[2L]], 1L))
        }
    }
    if (record) .Internal(rportGrid("record", kind, arg))
    invisible(result)
}
upViewport <- function(n = 1, recording = TRUE) .moveViewport("up", n, TRUE)
downViewport <- function(name, strict = FALSE, recording = TRUE)
    .moveViewport("down", list(.viewportName(name), as.integer(strict)), TRUE)
seekViewport <- function(name, recording = TRUE)
    .moveViewport("seek", list(.viewportName(name), 0L), TRUE)

.recordingOrigin <- new.env(parent = emptyenv())
.recordingOrigin$id <- basename(tempfile("grid-recording-"))

.replayGrid <- function(commands, origin) {
    commands <- as.list(commands)
    kinds <- names(commands)
    if (length(kinds) != length(commands) || !all(kinds %in% c("page", "push", "pop", "draw", "up", "seek", "down")))
        stop("invalid grid recording commands")
    for (i in seq_along(commands)) {
        if (kinds[i] == "draw" && !is.grob(commands[[i]])) stop("invalid grid object")
        if (kinds[i] == "push" && !inherits(commands[[i]], "viewport")) stop("invalid viewport")
        if (kinds[i] %in% c("pop", "up") && !is.numeric(commands[[i]]))
            stop("invalid viewport pop")
        if (kinds[i] %in% c("down", "seek")) {
            step <- commands[[i]]
            if (!is.list(step) || length(step) != 2L || !is.character(step[[1L]]) ||
                length(step[[1L]]) != 1L || !is.numeric(step[[2L]]) || length(step[[2L]]) != 1L)
                stop("invalid viewport path")
        }
    }
    # Restore the display list as we draw. A later metric may name an
    # earlier grob, and recordPlot() on the restored page needs its commands.
    # The snapshot is independent of the target device; each public step
    # records once, while children and implicit viewport changes stay private.
    draw_step <- function(i) {
        if (kinds[i] %in% c("up", "seek", "down"))
            return(.moveViewport(kinds[i], commands[[i]], TRUE))
        switch(kinds[i], page = grid.newpage(), push = .pushViewport(commands[[i]], TRUE),
               pop = .popViewport(commands[[i]], TRUE), draw = grid.draw(commands[[i]]))
    }
    first_device_command <- match(TRUE, kinds %in% c("page", "push", "pop"))
    if (!is.na(first_device_command) && is.environment(origin) &&
        identical(origin$id, .recordingOrigin$id) && !identical(origin, .recordingOrigin)) {
        # The original device retries from the beginning when a serialized
        # grid callback first needs restoration in the recording session.
        if (first_device_command == 1L) grid.newpage(FALSE)
        else for (i in seq_len(first_device_command - 1L)) draw_step(i)
        if (kinds[1L] != "page") grid.newpage(FALSE)
    } else if (length(kinds) && kinds[1L] != "page") {
        .Internal(rportGrid("replaypage"))
    }
    for (i in seq_along(commands)) draw_step(i)
    invisible(NULL)
}
