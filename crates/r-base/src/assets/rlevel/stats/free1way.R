## GNU's rfree1way exactly — the randomization-stream arrangement: one
## uniform vector transformed through the inverse link shifted by delta.
.rfree1way <- function(n, delta = 0, link = c("logit", "probit", "cloglog", "loglog")) {
    logU <- log(ret <- runif(n))
    link <- match.arg(link)
    trt <- (abs(delta) > 0)
    if (link == "logit") {
        ret[trt] <- plogis(qlogis(logU[trt], log.p = TRUE) + delta[trt])
    } else if (link == "probit") {
        ret[trt] <- pnorm(qnorm(logU[trt], log.p = TRUE) + delta[trt])
    } else if (link == "cloglog") {
        ret[trt] <- 1 - exp(-exp(log(-log1p(-exp(logU[trt]))) + delta[trt]))
    } else {
        ret[trt] <- exp(-exp(log(-log(exp(logU[trt]))) + delta[trt]))
    }
    ret
}

## GNU's rfree1way exactly — the allocation lattice: groups expanding by
## the allocation ratios, blocks by strata, the response shifting by
## delta over the control exactly as the arrangement arranges.
rfree1way <- function(n, prob = NULL, alloc_ratio = 1,
                      blocks = if (is.null(prob)) 1 else ncol(prob),
                      strata_ratio = 1, delta = 0, offset = 0,
                      link = c("logit", "probit", "cloglog", "loglog")) {
    B <- blocks
    K <- length(delta) + 1
    if (is.null(names(delta)))
        names(delta) <- LETTERS[seq_len(K)[-1]]
    if (length(alloc_ratio) == 1L)
        alloc_ratio <- rep_len(alloc_ratio, K - 1)
    if (length(alloc_ratio) != K - 1L)
        stop("invalid argument 'alloc_ratio'")
    if (length(strata_ratio) == 1L)
        strata_ratio <- rep_len(strata_ratio, B - 1)
    if (length(strata_ratio) != B - 1L)
        stop("invalid argument 'strata_ratio'")
    N <- n * matrix(c(1, alloc_ratio), nrow = B, ncol = K, byrow = TRUE) *
             matrix(c(1, strata_ratio), nrow = B, ncol = K)
    rownames(N) <- paste0("block", seq_len(B))
    ctrl <- "Control"
    colnames(N) <- c(ctrl, names(delta))
    trt <- gl(K, 1, labels = colnames(N))
    blk <- gl(B, 1, labels = rownames(N))
    ret <- expand.grid(blocks = blk, groups = trt)
    if (B == 1L) ret$blocks <- NULL
    ret <- ret[rep(seq_len(nrow(ret)), times = N), , drop = FALSE]
    if (length(offset) <= K)
        offset <- rep_len(offset, K)[ret$groups]
    if (length(offset) != nrow(ret))
        stop("invalid argument 'offset'")
    ret$y <- .rfree1way(nrow(ret),
                        delta = offset + c(0, delta)[ret$groups],
                        link = link)
    if (is.null(prob)) return(ret)
    if (!is.matrix(prob))
        prob <- matrix(prob, nrow = nrow(prob), ncol = B)
    prob <- prop.table(prob, margin = 2L)
    ret <- do.call("rbind", lapply(1:ncol(prob), function(b) {
        if (B > 1)
            ret <- subset(ret, blocks == levels(blocks)[b])
        ret$y <- cut(ret$y, breaks = c(-Inf, cumsum(prob[, b])),
                     labels = paste0("Y", 1:nrow(prob)), ordered_result = TRUE)
        ret
    }))
    ret
}

## GNU's ppplot exactly — the probability-probability curve as a stepfun:
## the pooled sample evaluating both empirical distributions, identical
## consecutive pairs collapsing, the curve leading from zero exactly as
## the arrangement arranges.
ppplot <- function(x, y, plot.it = TRUE,
                   xlab = paste("Cumulative probabilities for", deparse1(substitute(x))),
                   ylab = paste("Cumulative probabilities for", deparse1(substitute(y))),
                   main = "P-P plot", ..., conf.level = NULL,
                   conf.args = list(link = "logit", type = "Wald", col = NA, border = NULL)) {
    z <- sort(c(x, y))
    ex <- ecdf(x)
    ey <- ecdf(y)
    px <- ex(z)
    py <- ey(z)
    keep <- rep(TRUE, length(z))
    for (i in seq_along(z)) {
        if (i > 1 && px[i] == px[i - 1] && py[i] == py[i - 1])
            keep[i] <- FALSE
    }
    kx <- px[keep]
    ky <- py[keep]
    ret <- stepfun(kx, c(0, ky))
    if (!plot.it)
        return(ret)
    ret
}

