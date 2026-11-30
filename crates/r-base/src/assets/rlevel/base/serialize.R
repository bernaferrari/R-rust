## serialize/unserialize — the public RBG1 stream contract. The private
## entrypoints validate in forcing order: connection first, then options,
## then the object exactly once. ASCII serialization and reference hooks
## are unsupported hard errors; xdr and versions 2/3 are accepted binary
## compatibility hints only.
serialize <- function(object, connection, ascii = FALSE, xdr = TRUE,
                      version = NULL, refhook = NULL) {
    if (missing(connection))
        stop('argument "connection" is missing, with no default')
    .rbg_serialize(object, connection, ascii, xdr, version, refhook)
}

unserialize <- function(connection, refhook = NULL) {
    if (missing(connection))
        stop('argument "connection" is missing, with no default')
    .rbg_unserialize(connection, refhook)
}
