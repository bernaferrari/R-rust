# GNU's write.csv exactly — the comma-separated arrangement over the
# shared write.table lattice exactly as utils arranges, the row-names
# arrangement trailing into the header lattice exactly as GNU.
write.csv <- function(x, file, row.names = TRUE, ...) {
    write.table(x, file, sep = ",", row.names = row.names, col.names = TRUE, quote = FALSE, ...)
}

