# The portable Type-1 device constructor supersedes GNU's native .External
# shell while keeping the exported grDevices name and calling surface.
postscript <- .Primitive("postscript")
