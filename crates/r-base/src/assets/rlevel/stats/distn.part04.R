# GNU's Wilcoxon distribution wrapper rides the registered nmath kernel.
# rport's kernel cache is session-owned rather than GNU's process-global
# workspace, so there is no user-visible wilcox_free hook to schedule here.
pwilcox <- function(q, m, n, lower.tail = TRUE, log.p = FALSE)
    .Call(C_pwilcox, q, m, n, lower.tail, log.p)
