# GNU's hclust exactly as the agglomerative construction arranges —
# complete linkage by default, the merge table encoding leaves negative
# and clusters by formation step, heights non-decreasing.
hclust <- function(d, method = "complete", members = NULL) {
    n <- attr(d, "Size")
    if (is.null(n)) stop("invalid dissimilarities")
    # Expand the packed lower triangle into a full matrix — rows and
    # columns indexed by observation.
    dm <- matrix(0, n, n)
    k <- 1
    for (i in 1:(n - 1)) {
        for (j in (i + 1):n) {
            dm[i, j] <- d[k]
            dm[j, i] <- d[k]
            k <- k + 1
        }
    }
    # Agglomeration over live clusters exactly as the nearest-neighbor
    # semantics arrange: each step merges the closest pair, the complete
    # linkage answering the maximum pairwise distance.
    merge <- matrix(0L, n - 1, 2)
    height <- numeric(n - 1)
    # Live clusters: a list of index vectors keyed by cluster id; negative
    # singleton ids are leaves exactly as the merge encoding arranges.
    clusters <- vector("list", 2 * n - 1)
    for (i in 1:n) clusters[[i]] <- i
    live <- 1:n
    ndist <- list()
    cdist <- function(a, b) {
        # complete linkage — maximum pairwise over members
        m <- 0
        for (u in clusters[[a]]) for (v in clusters[[b]]) {
            if (dm[u, v] > m) m <- dm[u, v]
        }
        m
    }
    for (step in 1:(n - 1)) {
        # find the closest live pair
        best <- Inf
        bi <- 0; bj <- 0
        for (ii in 1:(length(live) - 1)) {
            for (jj in (ii + 1):length(live)) {
                a <- live[ii]; b <- live[jj]
                key <- paste(min(a, b), max(a, b))
                dd <- ndist[[key]]
                if (is.null(dd)) {
                    dd <- cdist(a, b)
                    ndist[[key]] <- dd
                }
                if (dd < best) {
                    best <- dd; bi <- ii; bj <- jj
                }
            }
        }
        a <- live[bi]; b <- live[bj]
        # merge encoding: singleton leaves negative, prior clusters positive
        encode <- function(id) {
            if (length(clusters[[id]]) == 1 && id <= n) -clusters[[id]][1]
            else {
                # cluster formed at step id - n
                id - n
            }
        }
        # GNU's hcass2 orientation exactly: leaves precede clusters in
        # mixed merges, smaller steps first among cluster pairs, smaller
        # observation numbers first among leaf pairs.
        is_leaf <- function(id) length(clusters[[id]]) == 1 && id <= n
        if (!is_leaf(a) && is_leaf(b)) { tmp <- a; a <- b; b <- tmp
        } else if (!is_leaf(a) && !is_leaf(b) && (a - n) > (b - n)) { tmp <- a; a <- b; b <- tmp
        } else if (is_leaf(a) && is_leaf(b) && clusters[[a]][1] > clusters[[b]][1]) { tmp <- a; a <- b; b <- tmp }
        ea <- encode(a); eb <- encode(b)
        merge[step, 1] <- ea
        merge[step, 2] <- eb
        height[step] <- best
        nid <- n + step
        clusters[[nid]] <- c(clusters[[a]], clusters[[b]])
        live <- live[-c(bi, bj)]
        live <- c(live, nid)
    }
    # GNU's hcass2 traversal exactly: the root pair expands recursively,
    # each cluster reference replaced in place by its pair exactly as the
    # dendrogram arrangement descends.
    ord <- c(merge[n - 1, 1], merge[n - 1, 2])
    for (i in rev(seq_len(n - 2))) {
        pos <- which(ord == i)[1]
        if (!is.na(pos)) {
            before <- if (pos > 1) ord[1:(pos - 1)] else integer(0)
            after <- if (pos < length(ord)) ord[(pos + 1):length(ord)] else integer(0)
            ord <- c(before, merge[i, 1], merge[i, 2], after)
        }
    }
    ord <- as.integer(-ord)
    structure(list(merge = merge, height = height, order = ord,
                   labels = seq_len(n), method = method,
                   call = quote(hclust()), dist.method = "euclidean"),
              class = "hclust")
}

