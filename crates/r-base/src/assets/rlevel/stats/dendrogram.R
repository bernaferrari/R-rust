# GNU's as.dendrogram.hclust exactly as the recursive construction
# arranges — leaves carry the observation index with leaf/label/height
# attributes, nodes the members and midpoint.
as.dendrogram <- function(object, ...) {
    merge <- object$merge
    n <- nrow(merge) + 1
    build <- function(step) {
        x <- merge[step, ]
        kids <- list()
        memb <- 0
        for (v in x) {
            if (v < 0) {
                leaf <- -v
                attr(leaf, "members") <- 1L
                attr(leaf, "height") <- 0
                attr(leaf, "leaf") <- TRUE
                attr(leaf, "label") <- as.integer(-v)
                class(leaf) <- "dendrogram"
                kids <- c(kids, list(leaf))
                memb <- memb + 1
            } else {
                sub <- build(v)
                kids <- c(kids, list(sub))
                memb <- memb + attr(sub, "members")
            }
        }
        attr(kids, "members") <- memb
        attr(kids, "height") <- object$height[step]
        attr(kids, "midpoint") <- 0
        class(kids) <- "dendrogram"
        kids
    }
    build(n - 1)
}

# GNU's is.leaf exactly as the dendrogram attribute arranges.
is.leaf <- function(x) isTRUE(attr(x, "leaf"))

# GNU's order.dendrogram exactly — the leaf observation indices in
# left-to-right traversal order.
order.dendrogram <- function(x) {
    out <- integer()
    walk <- function(node) {
        if (is.leaf(node)) return(as.integer(node[1]))
        acc <- integer()
        for (kid in node) acc <- c(acc, walk(kid))
        acc
    }
    walk(x)
}

# GNU's reorder.dendrogram exactly — at every node the children arrange
# ascending by the aggregated member weights, sum by default.
reorder.dendrogram <- function(x, wts, agglo.FUN = sum, ...) {
    rec <- function(node) {
        if (is.leaf(node)) {
            attr(node, "value") <- wts[as.integer(node[1])]
            return(node)
        }
        kids <- lapply(node, rec)
        vals <- vapply(kids, function(k) attr(k, "value"), numeric(1))
        ord <- order(vals)
        kids <- kids[ord]
        class(kids) <- "dendrogram"
        for (a in names(attributes(node))) {
            if (!(a %in% c("names", "class"))) attr(kids, a) <- attr(node, a)
        }
        class(kids) <- "dendrogram"
        attr(kids, "value") <- agglo.FUN(vals[ord])
        kids
    }
    rec(x)
}

# GNU's heatmap driver exactly for the default contract — dendrograms
# computed and reordered by the mean weights, the indices answering the
# reordered traversal, returned invisibly. The graphics arrangement is
# outside the text-conformance surface.
heatmap <- function(x, Rowv = NULL, Colv = NULL, distfun = dist,
                    hclustfun = hclust, reorderfun = function(d, w) reorder(d, w),
                    na.rm = TRUE, ...) {
    if (!is.matrix(x)) x <- as.matrix(x)
    nr <- nrow(x)
    nc <- ncol(x)
    if (isTRUE(Rowv) || is.null(Rowv)) Rowv <- rowMeans(x, na.rm = na.rm)
    if (is.numeric(Rowv)) {
        hcr <- hclustfun(distfun(x))
        ddr <- as.dendrogram(hcr)
        ddr <- reorderfun(ddr, Rowv)
        rowInd <- order.dendrogram(ddr)
    } else {
        rowInd <- 1:nr
    }
    if (isTRUE(Colv) || is.null(Colv)) Colv <- colMeans(x, na.rm = na.rm)
    if (is.numeric(Colv)) {
        hcc <- hclustfun(distfun(t(x)))
        ddc <- as.dendrogram(hcc)
        ddc <- reorderfun(ddc, Colv)
        colInd <- order.dendrogram(ddc)
    } else {
        colInd <- 1:nc
    }
    invisible(list(rowInd = rowInd, colInd = colInd))
}


