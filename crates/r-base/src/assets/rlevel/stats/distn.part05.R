# GNU's signrank and Wilcoxon density/distribution wrappers ride the
# registered nmath kernels exactly as the package-native arrangement does.
dsignrank <- function(x, n, log = FALSE)
    .Call(C_dsignrank, x, n, log)

dwilcox <- function(x, m, n, log = FALSE)
    .Call(C_dwilcox, x, m, n, log)

psignrank <- function(q, n, lower.tail = TRUE, log.p = FALSE)
    .Call(C_psignrank, q, n, lower.tail, log.p)
