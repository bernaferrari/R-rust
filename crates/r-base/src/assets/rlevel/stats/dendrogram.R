# GNU's dendrogram implementation (ported from src/library/stats/R/dendrogram.R),
# with non-recursive as.dendrogram.hclust, as.hclust.dendrogram, midcache.dendrogram,
# reorder.dendrogram, and str.dendrogram.

.validity.hclust <- function(x, merge = x$merge, order = TRUE) {
    if (!is.matrix(merge) || ncol(merge) != 2L)
        return("invalid dendrogram")
    if (any(as.integer(merge) != merge))
        return("'merge' component in dendrogram must be integer")
    n1 <- nrow(merge)
    n <- n1 + 1L
    if (length(x$height) != n1) return("'height' is of wrong length")
    if (order && length(x$order) != n) return("'order' is of wrong length")
    if (identical(sort(as.integer(merge)), c(-(n:1L), +seq_len(n - 2L))))
        TRUE
    else
        "'merge' matrix has invalid contents"
}

as.dendrogram <- function(object, ...) UseMethod("as.dendrogram")

as.dendrogram.dendrogram <- function(object, ...) object

as.dendrogram.hclust <- function(object, hang = -1, check = TRUE, ...) {
    nolabels <- is.null(object$labels)
    merge <- object$merge
    if (check && !isTRUE(msg <- .validity.hclust(object, merge, order = nolabels)))
        stop(msg)
    if (nolabels)
        object$labels <- seq_along(object$order)
    z <- list()
    nMerge <- length(oHgt <- object$height)
    hMax <- oHgt[nMerge]
    for (k in 1L:nMerge) {
        x <- merge[k, ]
        if (any(neg <- x < 0))
            h0 <- if (hang < 0) 0 else max(0, oHgt[k] - hang * hMax)
        if (all(neg)) {
            zk <- as.list(-x)
            attr(zk, "members") <- 2L
            attr(zk, "midpoint") <- 0.5
            objlabels <- object$labels[-x]
            attr(zk[[1L]], "label") <- objlabels[1L]
            attr(zk[[2L]], "label") <- objlabels[2L]
            attr(zk[[1L]], "members") <- attr(zk[[2L]], "members") <- 1L
            attr(zk[[1L]], "height")  <- attr(zk[[2L]], "height") <- h0
            attr(zk[[1L]], "leaf")    <- attr(zk[[2L]], "leaf") <- TRUE
        } else if (any(neg)) {
            X <- as.character(x)
            isL <- x[1L] < 0
            zk <-
                if (isL) list(-x[1L], z[[X[2L]]])
                else     list(z[[X[1L]]], -x[2L])
            attr(zk, "members") <- attr(z[[X[1 + isL]]], "members") + 1L
            attr(zk, "midpoint") <-
                (.memberDend(zk[[1L]]) + attr(z[[X[1 + isL]]], "midpoint")) / 2
            attr(zk[[2 - isL]], "members") <- 1L
            attr(zk[[2 - isL]], "height") <- h0
            attr(zk[[2 - isL]], "label") <- object$labels[-x[2 - isL]]
            attr(zk[[2 - isL]], "leaf") <- TRUE
            z[[X[1 + isL]]] <- NULL
        } else {
            x <- as.character(x)
            zk <- list(z[[x[1L]]], z[[x[2L]]])
            attr(zk, "members") <- attr(z[[x[1L]]], "members") +
                attr(z[[x[2L]]], "members")
            attr(zk, "midpoint") <- (attr(z[[x[1L]]], "members") +
                                     attr(z[[x[1L]]], "midpoint") +
                                     attr(z[[x[2L]]], "midpoint")) / 2
            z[[x[1L]]] <- z[[x[2L]]] <- NULL
        }
        attr(zk, "height") <- oHgt[k]
        z[[as.character(k)]] <- zk
    }
    structure(z[[as.character(k)]], class = "dendrogram")
}

nleaves <- function(node) {
    if (is.leaf(node))
        return(1L)
    todo <- NULL
    count <- 0L
    repeat {
        while (length(node)) {
            child <- node[[1L]]
            node <- node[-1L]
            if (is.leaf(child)) {
                count <- count + 1L
            } else {
                todo <- list(node = child, todo = todo)
            }
        }
        if (is.null(todo)) {
            break
        } else {
            node <- todo$node
            todo <- todo$todo
        }
    }
    count
}

as.hclust.dendrogram <- function(x, ...) {
    stopifnot(is.list(x), length(x) == 2L)
    n <- nleaves(x)
    stopifnot(n == attr(x, "members"))

    ord <- integer(n)
    labsu <- character(n)

    n.h <- n - 1L
    height <- numeric(n.h)
    myIdx <- matrix(NA_integer_, 2L, n.h)
    merge <- matrix(NA_integer_, 2L, n.h)

    position <- 0L
    stack <- NULL
    leafCount <- 0L
    nodeCount <- 0L
    repeat {
        while (length(x)) {
            if (position == 0L) {
                nodeCount <- nodeCount + 1L
                myNodeIndex <- nodeCount
                if (nodeCount != 1L) {
                    myIdx[, nodeCount] <- c(stack$position, stack$myNodeIndex)
                }
                height[nodeCount] <- attr(x, "height")
            }
            position <- position + 1L
            child <- x[[1L]]
            x <- x[-1L]
            if (is.leaf(child)) {
                leafCount <- leafCount + 1L
                labsu[leafCount] <- attr(child, "label")
                ord[leafCount] <- as.integer(child)
                merge[position, myNodeIndex] <- -ord[leafCount]
            } else {
                stopifnot(length(child) == 2L)
                stack <- list(node = x, position = position,
                              myNodeIndex = myNodeIndex, stack = stack)
                x <- child
                position <- 0L
            }
        }
        if (is.null(stack)) {
            break
        }
        position <- stack$position
        x <- stack$node
        myNodeIndex <- stack$myNodeIndex
        stack <- stack$stack
    }

    iOrd <- sort.list(ord)
    if (!identical(ord[iOrd], seq_len(n)))
        stop(gettextf(
            "dendrogram entries must be 1,2,..,%d (in any order), to be coercible to \"hclust\"",
            n), domain = NA)

    ii <- sort.list(height, decreasing = TRUE)[n.h:1L]
    stopifnot(ii[n.h] == 1L)

    k <- seq_len(n.h - 1L)
    merge[t(myIdx[, ii[k]])] <- +k

    structure(list(merge = t(merge[, ii]),
                   height = height[ii],
                   order = ord,
                   labels = labsu[iOrd],
                   call = match.call(),
                   method = NA_character_,
                   dist.method = NA_character_),
              class = "hclust")
}

.memberDend <- function(x) {
    attr(x, "x.member") %||% (attr(x, "members") %||% 1L)
}

.midDend <- function(x) attr(x, "midpoint") %||% 0

midcache.dendrogram <- function(x, type = "hclust", quiet = FALSE) {
    type <- match.arg(type)
    stopifnot(inherits(x, "dendrogram"))
    setmid <- function(d, type) {
        depth <- 0L
        kk <- integer()
        jj <- integer()
        dd <- list()
        repeat {
            if (!is.leaf(d)) {
                k <- length(d)
                if (k < 1)
                    stop("dendrogram node with non-positive #{branches}")
                depth <- depth + 1L
                kk[depth] <- k
                if (storage.mode(jj) != storage.mode(kk))
                    storage.mode(jj) <- storage.mode(kk)
                dd[[depth]] <- d
                d <- d[[jj[depth] <- 1L]]
                next
            }
            while (depth) {
                k <- kk[depth]
                j <- jj[depth]
                r <- dd[[depth]]
                r[[j]] <- unclass(d)
                if (j < k) break
                depth <- depth - 1L
                midS <- sum(vapply(r, .midDend, 0))
                if (!quiet && type == "hclust" && k != 2)
                    warning("midcache() of non-binary dendrograms only partly implemented")
                attr(r, "midpoint") <- (.memberDend(r[[1L]]) + midS) / 2
                d <- r
            }
            if (!depth) break
            dd[[depth]] <- r
            d <- r[[jj[depth] <- j + 1L]]
        }
        d
    }
    setmid(x, type = type)
}

print.dendrogram <- function(x, digits = getOption("digits"), ...) {
    cat("'dendrogram' ")
    if (is.leaf(x))
        cat("leaf '", format(attr(x, "label"), digits = digits), "'", sep = "")
    else
        cat("with", length(x), "branches and",
            attr(x, "members"), "members total")
    cat(", at height", format(attr(x, "height"), digits = digits), "\n")
    invisible(x)
}

str.dendrogram <- function(object, max.level = NA, digits.d = 3L, give.attr = FALSE,
                           wid = getOption("width"), nest.lev = 0L, indent.str = "",
                           last.str = getOption("str.dendrogram.last", "`"), stem = "--", ...) {
    pasteLis <- function(lis, dropNam, sep = " = ") {
        lis <- lis[!(names(lis) %in% dropNam)]
        fl <- sapply(lis, format, digits = digits.d)
        paste(paste(names(fl), fl, sep = sep), collapse = ", ")
    }

    todo <- NULL
    repeat {
        istr <- sub(" $", last.str, indent.str)
        cat(istr, stem, sep = "")

        at <- attributes(object)
        memb <- at[["members"]]
        hgt <- at[["height"]]
        if (!is.leaf(object)) {
            le <- length(object)
            if (give.attr) {
                if (nzchar(at <- pasteLis(at, c("class", "height", "members"))))
                    at <- paste(",", at)
            }
            cat("[dendrogram w/ ", le, " branches and ", memb, " members at h = ",
                format(hgt, digits = digits.d), if (give.attr) at, "]",
                if (!is.na(max.level) && nest.lev == max.level) " ..", "\n", sep = "")
            if (is.na(max.level) || nest.lev < max.level) {
                nest.lev <- nest.lev + 1L
                todo <- list(object = object[[le]], nest.lev = nest.lev,
                             indent.str = paste(indent.str, "  "), todo = todo)
                indent.str <- paste(indent.str, " |")
                while ((le <- le - 1L) > 0L) {
                    todo <- list(object = object[[le]], nest.lev = nest.lev,
                                 indent.str = indent.str, todo = todo)
                }
            }
        } else {
            cat("leaf",
                if (is.character(at$label)) paste("", at$label, "", sep = '"') else
                format(object, digits = digits.d), "")
            any.at <- hgt != 0
            if (any.at) cat("(h=", format(hgt, digits = digits.d))
            if (memb != 1)
                cat(if (any.at) ", " else { any.at <- TRUE; "(" }, "memb= ", memb, sep = "")
            at <- pasteLis(at, c("class", "height", "members", "leaf", "label"))
            if (any.at || nzchar(at)) cat(if (!any.at) "(", at, ")")
            cat("\n")
        }
        if (is.null(todo)) {
            break
        } else {
            object <- todo$object
            nest.lev <- todo$nest.lev
            indent.str <- todo$indent.str
            todo <- todo$todo
        }
    }
    invisible()
}

`[[.dendrogram` <- function(x, ..., drop = TRUE) {
    if (!is.null(r <- NextMethod("[[")))
        structure(r, class = "dendrogram")
}

nobs.dendrogram <- function(object, ...) attr(object, "members")

cut.dendrogram <- function(x, h, ...) {
    LOWER <- list()
    X <- 1
    assignNodes <- function(subtree, h) {
        if (!is.leaf(subtree)) {
            if (!(K <- length(subtree)))
                stop("non-leaf subtree of length 0")
            new.mem <- 0L
            for (k in 1L:K) {
                sub <- subtree[[k]]
                if (attr(sub, "height") <= h) {
                    at <- attributes(sub)
                    at$leaf <- TRUE
                    at$class <- NULL
                    at$x.member <- at$members
                    new.mem <- new.mem + (at$members <- 1L)
                    at$label <- paste("Branch", X)
                    subtree[[k]] <- X
                    attributes(subtree[[k]]) <- at
                    class(sub) <- "dendrogram"
                    LOWER[[X]] <<- sub
                    X <<- X + 1
                } else {
                    subtree[[k]] <- assignNodes(sub, h)
                    new.mem <- new.mem + attr(subtree[[k]], "members")
                }
            }
            attr(subtree, "x.member") <- attr(subtree, "members")
            attr(subtree, "members") <- new.mem
        }
        subtree
    }
    list(upper = assignNodes(x, h), lower = LOWER)
}

is.leaf <- function(object) (is.logical(L <- attr(object, "leaf"))) && L

order.dendrogram <- function(x) {
    if (!inherits(x, "dendrogram"))
        stop("'order.dendrogram' requires a dendrogram")
    if (is.list(x))
        unlist(x)
    else
        as.vector(x)
}

reorder.dendrogram <- function(x, wts, agglo.FUN = sum, ...) {
    if (!inherits(x, "dendrogram"))
        stop("'reorder.dendrogram' requires a dendrogram")
    agglo.FUN <- match.fun(agglo.FUN)
    oV <- function(x, wts) {
        depth <- 0L
        kk <- jj <- integer()
        xx <- list()
        repeat {
            if (is.leaf(x))
                attr(x, "value") <- wts[x[1L]]
            else {
                k <- length(x)
                if (k == 0L) stop("invalid (length 0) node in dendrogram")
                depth <- depth + 1L
                kk[depth] <- k
                if (storage.mode(jj) != storage.mode(kk))
                    storage.mode(jj) <- storage.mode(kk)
                xx[[depth]] <- x
                x <- x[[jj[depth] <- 1L]]
                next
            }
            while (depth) {
                b <- x
                x <- xx[[depth]]
                j <- jj[depth]
                x[[j]] <- b
                if (j < kk[depth]) break
                depth <- depth - 1L
                vals <- vapply(x, attr, numeric(1L), which = "value")
                iOrd <- sort.list(vals)
                attr(x, "value") <- agglo.FUN(vals[iOrd])
                x[] <- x[iOrd]
            }
            if (!depth) break
            xx[[depth]] <- x
            x <- x[[jj[depth] <- j + 1L]]
        }
        x
    }
    midcache.dendrogram(oV(x, wts))
}

rev.dendrogram <- function(x) {
    if (is.leaf(x))
        return(x)
    k <- length(x)
    if (k < 1)
        stop("dendrogram non-leaf node with non-positive #{branches}")
    r <- x
    for (j in 1L:k)
        r[[j]] <- rev(x[[k + 1 - j]])
    midcache.dendrogram(r)
}

labels.dendrogram <- function(object, ...) {
    if (is.list(object))
        rapply(object, attr, which = "label")
    else
        attr(object, "label")
}

merge.dendrogram <- function(x, y, ..., height,
                             adjust = c("auto", "add.max", "none")) {
    stopifnot(inherits(x, "dendrogram"), inherits(y, "dendrogram"))
    if ((adjust <- match.arg(adjust)) == "auto")
        adjust <-
            if (min(unlist(x)) == 1 && min(unlist(y)) == 1)
                "add.max"
            else
                "none"
    if (adjust == "add.max") {
        add.ifleaf <- function(i, add) if (is.leaf(i)) i + add else i
        add <- max(unlist(x))
        y <- dendrapply(y, add.ifleaf, add = add)
    }
    r <- list(x, y)
    if (length(xtr <- list(...))) {
        if (!all(is.d <- vapply(xtr, inherits, NA, what = "dendrogram"))) {
            xpr <- substitute(c(...))
            nms <- sapply(xpr[-1][!is.d], deparse, nlines = 1L)
            msg <- ngettext(length(nms),
                            "extra argument %s is not of class \"%s\"",
                            "extra arguments %s are not of class \"%s\"")
            stop(sprintf(msg, paste(nms, collapse = ", "), "dendrogram"),
                 domain = NA)
        }
        if (adjust == "add.max") {
            add <- max(add, unlist(y))
            for (i in seq_along(xtr)) {
                if (i > 1L) add <- max(add, unlist(xtr[i - 1L]))
                xtr[[i]] <- dendrapply(xtr[[i]], add.ifleaf, add = add)
            }
        }
        r <- c(r, xtr)
    }
    attr(r, "members") <- sum(vapply(r, attr, 0L, which = "members"))
    h.max <- max(vapply(r, attr, 0., which = "height"))
    if (missing(height) || is.null(height))
        height <- 1.1 * h.max
    else if (height < h.max) {
        msg <- gettextf("'height' must be at least %g, the maximal height of its components", h.max)
        stop(msg, domain = NA)
    }
    attr(r, "height") <- height
    class(r) <- "dendrogram"
    midcache.dendrogram(r, quiet = TRUE)
}

# GNU's heatmap driver for the default contract.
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
