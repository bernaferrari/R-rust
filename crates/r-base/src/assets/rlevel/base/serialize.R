## The connection determines the format when ascii is omitted (GNU serialize.R).
serialize <- function(object, connection, ascii = FALSE, xdr = TRUE,
                      version = NULL, refhook = NULL) {
    if (missing(connection))
        stop('argument "connection" is missing, with no default')
    if (!is.null(connection) && inherits(connection, "connection") && missing(ascii))
        ascii <- summary(connection)$text == "text"
    .rbg_serialize(object, connection, ascii, xdr, version, refhook)
}

unserialize <- function(connection, refhook = NULL) {
    if (missing(connection))
        stop('argument "connection" is missing, with no default')
    .rbg_unserialize(connection, refhook)
}

infoRDS <- function(file)
{
    if(is.character(file)) {
        con <- gzfile(file, "rb")
        on.exit(close(con))
    } else if (inherits(file, "connection"))
        con <- if(inherits(file, "url")) gzcon(file) else file
    else stop("bad 'file' argument")
    .Internal(serializeInfoFromConn(con))
}
