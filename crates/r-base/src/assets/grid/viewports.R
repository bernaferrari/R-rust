grid.layout <- function(nrow = 1, ncol = 1,
                        widths = unit(rep(1, ncol), "null"),
                        heights = unit(rep(1, nrow), "null")) {
    if (nrow < 1 || ncol < 1 || !is.unit(widths) || !is.unit(heights) ||
        length(widths) != ncol || length(heights) != nrow)
        stop("invalid grid layout")
    structure(list(widths = widths, heights = heights), class = "layout")
}

viewport <- function(x = .5, y = .5, width = 1, height = 1, default.units = "npc",
                     just = "centre", layout = NULL, layout.pos.row = NULL,
                     layout.pos.col = NULL, name = NULL) {
    if (!is.null(layout) && !inherits(layout, "layout")) stop("invalid grid layout")
    structure(list(x = unit(x, default.units), y = unit(y, default.units),
                   width = unit(width, default.units), height = unit(height, default.units),
                   hjust = resolveHJust(just, NULL), vjust = resolveVJust(just, NULL),
                   layout = layout, row = layout.pos.row, col = layout.pos.col, name = name),
              class = "viewport")
}

.pushViewport <- function(vp, record) {
    if (!inherits(vp, "viewport")) stop("invalid viewport")
    .Internal(rportGrid("push", vp$x, vp$y, vp$width, vp$height, vp$hjust, vp$vjust,
                        vp$row, vp$col, vp$layout$widths, vp$layout$heights))
    if (record) .Internal(rportGrid("record", "push", vp))
    invisible(NULL)
}

.popViewport <- function(n, record) {
    .Internal(rportGrid("pop", n))
    if (record) .Internal(rportGrid("record", "pop", n))
    invisible(NULL)
}

pushViewport <- function(..., recording = TRUE) {
    for (vp in list(...)) .pushViewport(vp, TRUE)
    invisible(NULL)
}

popViewport <- function(n = 1, recording = TRUE) .popViewport(n, TRUE)

.recordingOrigin <- new.env(parent = emptyenv())
.recordingOrigin$id <- paste(Sys.getpid(), format(Sys.time(), "%OS6"))

.replayGrid <- function(commands, origin) {
    commands <- as.list(commands)
    kinds <- names(commands)
    if (length(kinds) != length(commands) || !all(kinds %in% c("page", "push", "pop", "draw")))
        stop("invalid grid recording commands")
    for (i in seq_along(commands)) {
        if (kinds[i] == "draw" && !is.grob(commands[[i]])) stop("invalid grid object")
        if (kinds[i] == "push" && !inherits(commands[[i]], "viewport")) stop("invalid viewport")
        if (kinds[i] == "pop" && !is.numeric(commands[[i]])) stop("invalid viewport pop")
    }
    draw_step <- function(i) {
        switch(kinds[i], page = grid.newpage(FALSE), push = .pushViewport(commands[[i]], FALSE),
               pop = .popViewport(commands[[i]], FALSE), draw = grid.draw(commands[[i]], FALSE))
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
