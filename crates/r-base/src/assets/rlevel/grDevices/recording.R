# A portable recording carries its owned drawing commands across sessions.
recordPlot <- function(load = NULL, attach = NULL) {
    if (dev.cur() == 1L) stop("no current device to record from")
    recording <- .External2(C_getSnapshot)
    if (!is.null(attr(recording, "rport.grid.commands")))
        attr(recording, "rport.grid.origin") <- grid:::.recordingOrigin
    attr(recording, "load") <- as.character(load)
    attr(recording, "attach") <- as.character(attach)
    class(recording) <- "recordedplot"
    recording
}

replayPlot <- function(x, reloadPkgs = FALSE) {
    if (!inherits(x, "recordedplot")) stop('argument is not of class "recordedplot"')
    if (reloadPkgs) {
        for (package in attr(x, "load")) loadNamespace(package)
        for (package in attr(x, "attach")) library(package, character.only = TRUE)
    }
    commands <- attr(x, "rport.grid.commands")
    if (!is.null(commands)) return(invisible(grid:::.replayGrid(commands, attr(x, "rport.grid.origin"))))
    invisible(.External2(C_playSnapshot, x))
}

# Drawing produced in this private evaluation frame enters the device display list.
recordGraphics <- function(expr, list, env) {
    if (!is.list(list)) stop("invalid 'list' argument")
    if (!is.environment(env)) stop("invalid 'env' argument")
    eval(substitute(expr), list, env)
}


# A new standalone device must work without filesystem access. Automatic
# drawing can use the session's existing host surface at its own geometry.
.rportDefaultDevice <- function(file = NULL, width = 7, height = 7, ...)
    pdf(file = file, width = width, height = height, ...)
if (is.null(getOption("device.ask.default"))) options(device.ask.default = FALSE)
options(device = .rportDefaultDevice)
