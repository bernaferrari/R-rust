# GNU's kmeans() signature and multi-dimensional clustering surface.
kmeans <- function(x, centers, iter.max = 10L, nstart = 1L,
                   algorithm = c("Hartigan-Wong", "Lloyd", "Forgy", "MacQueen"),
                   trace = FALSE) {
    x <- as.matrix(x)
    m <- as.integer(nrow(x))
    if (is.na(m)) stop("invalid nrow(x)")
    p <- as.integer(ncol(x))
    if (is.na(p)) stop("invalid ncol(x)")
    if (missing(centers)) stop("'centers' must be a number or a matrix")
    nmeth <- switch(match.arg(algorithm),
                    "Hartigan-Wong" = 1L,
                    "Lloyd" = 2L, "Forgy" = 2L,
                    "MacQueen" = 3L)
    storage.mode(x) <- "double"
    if (length(centers) == 1L) {
        k <- as.integer(centers)
        if (is.na(k)) stop("invalid value of 'k'")
        if (k < 1L || k > m)
            stop("number of cluster centres must lie between 1 and nrow(x)", call. = FALSE)
        cn <- unique(x)
        mm <- nrow(cn)
        if (mm < k) stop("more cluster centers than distinct data points.")
        init_centers <- function() {
            if (nstart == 1L) {
                c0 <- x[sample.int(m, k), , drop = FALSE]
                if (!any(duplicated(c0))) return(c0)
            }
            cn[sample.int(mm, k), , drop = FALSE]
        }
    } else {
        centers <- as.matrix(centers)
        if (any(duplicated(centers))) stop("initial centers are not distinct")
        k <- as.integer(nrow(centers))
        if (is.na(k)) stop("invalid value of 'k'")
        if (m < k) stop("more cluster centers than data points")
        if (ncol(centers) != p) stop("must have same number of columns in 'x' and 'centers'")
        storage.mode(centers) <- "double"
        nstart <- 1L
        init_centers <- function() centers
    }
    iter.max <- as.integer(iter.max)
    if (is.na(iter.max) || iter.max < 1L) stop("'iter.max' must be positive")
    if (k == 1L) nmeth <- 3L

    run_once <- function(cent) {
        if (k == 1L) {
            cl <- rep(1L, m)
            cent[1L, ] <- colMeans(x)
            d2 <- rowSums((x - matrix(cent[1L, ], nrow = m, ncol = p, byrow = TRUE))^2)
            wss <- sum(d2)
            return(list(cluster = cl, centers = cent, wss = wss, size = m, iter = 1L, ifault = NULL))
        }
        cl <- integer(m)
        for (iter in seq_len(iter.max)) {
            for (i in seq_len(m)) {
                xi <- x[i, ]
                best <- 1L
                bd <- sum((xi - cent[1L, ])^2)
                for (j in 2L:k) {
                    d <- sum((xi - cent[j, ])^2)
                    if (d < bd) {
                        bd <- d
                        best <- j
                    }
                }
                cl[i] <- best
            }
            nc <- cent
            for (j in seq_len(k)) {
                idx <- which(cl == j)
                if (length(idx) > 0L) {
                    nc[j, ] <- colMeans(x[idx, , drop = FALSE])
                }
            }
            if (isTRUE(as.integer(trace) > 0L)) {
                cat(sprintf("KMNS(*, k=%d): iter=%3d\n", k, iter))
            }
            if (all(abs(nc - cent) < 1e-12)) {
                cent <- nc
                break
            }
            cent <- nc
        }
        sizes <- integer(k)
        wss <- numeric(k)
        for (j in seq_len(k)) {
            idx <- which(cl == j)
            sizes[j] <- length(idx)
            if (length(idx) > 0L) {
                subx <- x[idx, , drop = FALSE]
                wss[j] <- sum((subx - matrix(cent[j, ], nrow = length(idx), ncol = p, byrow = TRUE))^2)
            }
        }
        list(cluster = cl, centers = cent, wss = wss, size = sizes, iter = iter,
             ifault = if (nmeth == 1L) 0L else NULL)
    }

    best <- run_once(init_centers())
    if (nstart >= 2L && k > 1L) {
        best_tot <- sum(best$wss)
        for (s in 2L:nstart) {
            cand <- run_once(init_centers())
            cand_tot <- sum(cand$wss)
            if (cand_tot < best_tot) {
                best <- cand
                best_tot <- cand_tot
            }
        }
    }
    cent <- best$centers
    dimnames(cent) <- list(as.character(seq_len(k)), colnames(x))
    cl <- best$cluster
    names(cl) <- rownames(x)
    totss <- sum(scale(x, scale = FALSE)^2)
    tot.withinss <- sum(best$wss)
    structure(
        list(cluster = cl, centers = cent, totss = totss,
             withinss = best$wss, tot.withinss = tot.withinss,
             betweenss = totss - tot.withinss,
             size = best$size, iter = best$iter, ifault = best$ifault),
        class = "kmeans"
    )
}
