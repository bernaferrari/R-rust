gList <- function(...) {
    z <- list(...)
    for (x in z) if (!inherits(x, 'grob')) stop('only grobs allowed in gList')
    for (i in seq_along(z)) if (!is.null(z[[i]]$name)) names(z)[i] <- z[[i]]$name
    structure(z, class = 'gList')
}

gTree <- function(...,name=NULL,gp=NULL,vp=NULL,children=NULL,childrenvp=NULL,cl=NULL) {
    if (!is.null(childrenvp)) stop("gTree childrenvp is not supported")
    if (is.null(children)) children <- gList()
    if (!inherits(children, "gList")) stop("'children' must be a 'gList'")
    grob(..., name = name, gp = gp, vp = vp, children = children,
         childrenOrder = names(children), cl = c(cl, "gTree"))
}

grobTree <- function(...,name=NULL,gp=NULL,vp=NULL,childrenvp=NULL,cl=NULL) gTree(name=name,gp=gp,vp=vp,children=gList(...),childrenvp=childrenvp,cl=cl)

gPath <- function(...) {
    names <- list(...)
    if (!length(names) || any(!vapply(names, is.character, logical(1))))
        stop("invalid grob names")
    names <- unlist(strsplit(unlist(names), "::", fixed = TRUE), use.names = FALSE)
    if (!length(names) || any(!nzchar(names)))
        stop("a 'grob' path must contain at least one 'grob' name")
    structure(list(path = if (length(names) > 1L)
                       paste(names[-length(names)], collapse = "::") else NULL,
                   name = names[length(names)], n = length(names)),
              class = c("gPath", "path"))
}

getGrob <- function(gTree, gPath, strict = FALSE, grep = FALSE, global = FALSE) {
    if (!inherits(gTree, "gTree"))
        stop("it is only valid to get a child from a \"gTree\"")
    if (!is.logical(strict) || length(strict) != 1L ||
        !is.logical(grep) || !length(grep) ||
        !is.logical(global) || length(global) != 1L)
        stop("unsupported gPath matching options")
    if (anyNA(strict) || anyNA(grep) || anyNA(global)) stop("invalid matching option")
    if (is.character(gPath)) {
        path_names <- unlist(strsplit(gPath, "::", fixed = TRUE), use.names = FALSE)
        if (!length(path_names) || any(!nzchar(path_names))) stop("invalid 'gPath'")
        gPath <- structure(list(path = if (length(path_names) > 1L)
                                    paste(path_names[-length(path_names)], collapse = "::") else NULL,
                                name = path_names[length(path_names)], n = length(path_names)),
                           class = c("gPath", "path"))
    }
    if (!inherits(gPath, "gPath"))
        stop("invalid 'gPath'")
    names <- c(if (!is.null(gPath$path)) strsplit(gPath$path, "::", fixed = TRUE)[[1L]],
               gPath$name)
    use_grep <- rep(grep, length.out = length(names))
    name_matches <- function(pattern, value, use_grep) {
        if (is.null(value) || !nzchar(value)) return(FALSE)
        if (isTRUE(use_grep)) isTRUE(grepl(pattern, value)) else identical(as.character(pattern), value)
    }
    # One match stays a grob. Further matches become a gList, as growResult does.
    combine <- function(a, b) {
        items <- function(x) if (inherits(x, "gList")) x else list(x)
        structure(c(items(a), items(b)), class = "gList")
    }
    lookup <- function(tree, index) {
        if (!inherits(tree, "gTree")) return(NULL)
        found <- NULL
        pattern <- names[[index]]
        use <- use_grep[[index]]
        last <- index == length(names)
        for (child in tree$children) {
            child_name <- if (is.null(child$name)) "" else child$name
            hit <- NULL
            if (name_matches(pattern, child_name, use)) {
                hit <- if (last) child else lookup(child, index + 1L)
            } else if (!isTRUE(strict) && index == 1L) {
                hit <- lookup(child, 1L)
            }
            if (!is.null(hit)) {
                found <- if (is.null(found)) hit else combine(found, hit)
                if (!isTRUE(global)) break
            }
        }
        found
    }
    lookup(gTree, 1L)
}

editDetails <- function(x, specs) UseMethod('editDetails')

editGrob <- function(grob, gPath = NULL, ..., strict = FALSE, grep = FALSE,
         global = FALSE, warn = TRUE) {
    caller <- parent.frame()
    specs <- list(...)
    if (!is.logical(strict) || length(strict) != 1L ||
        !is.logical(grep) || !length(grep) ||
        !is.logical(global) || length(global) != 1L ||
        !is.logical(warn) || length(warn) != 1L)
        stop("unsupported gPath matching options")
    if (anyNA(strict) || anyNA(grep) || anyNA(global) || anyNA(warn)) stop("invalid matching option")
    if (!inherits(grob, "grob")) stop("invalid grob")
    if (length(specs) && (is.null(names(specs)) || any(!nzchar(names(specs)))))
        stop("all grob edits must be named")
    edit_one <- function(value) {
        value <- structure(lapply(value, identity), names = names(value), class = class(value))
        edit_method <- NULL
        for (class_name in class(value)) {
            candidate <- do.call("getS3method",
                list("editDetails", class_name, optional = TRUE), envir = caller)
            if (is.function(candidate)) {
                edit_method <- candidate
                break
            }
        }
        for (field in names(specs)) {
            if (field %in% c("gp", "vp", "name")) {
                if (field == "gp" && !is.null(specs[[field]]) && !inherits(specs[[field]], "gpar"))
                    stop("invalid 'gp' value")
                if (field == "gp" && !is.null(value$gp) && !is.null(specs$gp)) {
                    gp <- structure(lapply(value$gp, identity), names=names(value$gp), class=class(value$gp))
                    for (parameter in names(specs$gp)) gp[[parameter]] <- specs$gp[[parameter]]
                    value$gp <- gp
                } else value[[field]] <- specs[[field]]
            } else if (field %in% names(value)) {
                value[[field]] <- specs[[field]]
            } else if (isTRUE(warn)) warning(sprintf("slot '%s' not found", field))
        }
        if (!is.null(edit_method)) return(edit_method(value, specs))
        value
    }
    if (is.null(gPath))
        return(edit_one(grob))
    if (is.character(gPath)) {
        path_names <- unlist(strsplit(gPath, "::", fixed = TRUE), use.names = FALSE)
        if (!length(path_names) || any(!nzchar(path_names))) stop("invalid 'gPath'")
        gPath <- structure(list(path = if (length(path_names) > 1L)
                                    paste(path_names[-length(path_names)], collapse = "::") else NULL,
                                name = path_names[length(path_names)], n = length(path_names)),
                           class = c("gPath", "path"))
    }
    if (!inherits(grob, "gTree"))
        stop("it is only valid to edit a child of a \"gTree\"")
    if (!inherits(gPath, "gPath"))
        stop("invalid 'gPath'")
    names <- c(if (!is.null(gPath$path)) strsplit(gPath$path, "::", fixed = TRUE)[[1L]],
               gPath$name)
    # GNU recycles grep to one flag per path component. A true flag is grepl.
    use_grep <- rep(grep, length.out = length(names))
    name_matches <- function(pattern, value, use_grep) {
        if (is.null(value) || !nzchar(value)) return(FALSE)
        if (isTRUE(use_grep)) isTRUE(grepl(pattern, value)) else identical(as.character(pattern), value)
    }
    edit_path <- function(tree, index) {
        if (!inherits(tree, "gTree")) return(NULL)
        children <- structure(lapply(tree$children, identity), names = names(tree$children), class = class(tree$children))
        changed <- FALSE
        pattern <- names[[index]]
        use <- use_grep[[index]]
        last <- index == length(names)
        for (i in seq_along(children)) {
            child <- children[[i]]
            child_name <- if (is.null(child$name)) "" else child$name
            nested <- NULL
            if (name_matches(pattern, child_name, use)) {
                nested <- if (last) edit_one(child) else edit_path(child, index + 1L)
            } else if (!isTRUE(strict) && index == 1L) {
                nested <- edit_path(child, 1L)
            }
            if (!is.null(nested)) {
                children[[i]] <- nested
                changed <- TRUE
                if (!isTRUE(global)) break
            }
        }
        if (!changed) return(NULL)
        names(children) <- vapply(children, function(child) if (is.null(child$name)) "" else child$name, character(1))
        tree <- structure(lapply(tree, identity), names = names(tree), class = class(tree))
        tree$children <- children
        tree$childrenOrder <- names(children)
        tree
    }
    result <- edit_path(grob, 1L)
    if (is.null(result)) {
        if (isTRUE(warn)) warning(sprintf("'gPath' (%s) not found", paste(names, collapse = "::")))
        grob
    } else result
}

grobName <- function(grob = NULL, prefix = "GRID") {
    if (is.null(grob)) .nextName(prefix)
    else paste(prefix, class(grob)[1L], .nextName("") , sep = ".")
}

childNames <- function(gTree) {
    if (!inherits(gTree, "gTree"))
        stop("it is only valid to get children from a \"gTree\"")
    as.character(gTree$childrenOrder)
}

setChildren <- function(x, children) {
    if (!inherits(x, "gTree")) stop("'x' must be a 'gTree'")
    if (!inherits(children, "gList")) stop("'children' must be a 'gList'")
    x$children <- children
    x$childrenOrder <- names(children)
    x
}

addGrob <- function(gTree, child, gPath = NULL, strict = FALSE, grep = FALSE,
                    global = FALSE, warn = TRUE) {
    if (!inherits(gTree, "gTree")) stop("invalid 'gTree'")
    if (!is.grob(child)) stop("invalid 'child' grob")
    if (is.null(gPath)) {
        kids <- unclass(gTree$children)
        nm <- if (is.null(child$name)) .nextName(class(child)[1L]) else child$name
        child$name <- nm
        kids[[nm]] <- child
        gTree$children <- structure(kids, class = "gList")
        gTree$childrenOrder <- names(kids)
        return(gTree)
    }
    target <- getGrob(gTree, gPath, strict = strict, grep = grep, global = FALSE)
    if (is.null(target)) {
        if (isTRUE(warn)) warning("'gPath' not found")
        return(gTree)
    }
    setGrob(gTree, gPath, addGrob(target, child), strict = strict, grep = grep)
}

removeGrob <- function(gTree, gPath, strict = FALSE, grep = FALSE,
                       global = FALSE, warn = TRUE) {
    if (!inherits(gTree, "gTree")) stop("invalid 'gTree'")
    nm <- if (inherits(gPath, "gPath")) gPath$name else as.character(gPath)[1L]
    kids <- unclass(gTree$children)
    keep <- if (isTRUE(grep)) !grepl(nm, names(kids)) else names(kids) != nm
    if (all(keep)) {
        if (isTRUE(warn)) warning(sprintf("'gPath' (%s) not found", nm))
        return(gTree)
    }
    kids <- kids[keep]
    gTree$children <- structure(kids, class = "gList")
    gTree$childrenOrder <- names(kids)
    gTree
}

setGrob <- function(gTree, gPath, newGrob, strict = FALSE, grep = FALSE) {
    if (!inherits(gTree, "gTree")) stop("invalid 'gTree'")
    if (!is.grob(newGrob)) stop("invalid 'newGrob'")
    nm <- if (inherits(gPath, "gPath")) gPath$name else as.character(gPath)[1L]
    kids <- unclass(gTree$children)
    idx <- if (isTRUE(grep)) which(grepl(nm, names(kids))) else which(names(kids) == nm)
    if (!length(idx)) stop(sprintf("'gPath' (%s) not found", nm))
    i <- idx[1L]
    kids[[i]] <- newGrob
    if (!is.null(newGrob$name)) names(kids)[i] <- newGrob$name
    gTree$children <- structure(kids, class = "gList")
    gTree$childrenOrder <- names(kids)
    gTree
}

reorderGrob <- function(x, order) {
    if (!inherits(x, "gTree")) stop("invalid 'gTree'")
    kids <- unclass(x$children)
    if (is.character(order)) order <- match(order, names(kids))
    kids <- kids[order]
    x$children <- structure(kids, class = "gList")
    x$childrenOrder <- names(kids)
    x
}

gEdit <- function(...) {
    structure(list(...), class = "gEdit")
}

gEditList <- function(...) {
    edits <- list(...)
    if (!all(vapply(edits, inherits, logical(1L), "gEdit")))
        stop("'gEditList' can only contain 'gEdit' objects")
    structure(edits, class = "gEditList")
}

applyEdit <- function(x, edit) {
    if (is.null(edit)) return(x)
    if (!inherits(edit, "gEdit")) stop("invalid 'gEdit' object")
    do.call(editGrob, c(list(x), unclass(edit)))
}

applyEdits <- function(x, edits) {
    if (is.null(edits)) return(x)
    if (inherits(edits, "gEdit")) return(applyEdit(x, edits))
    if (!inherits(edits, "gEditList")) stop("invalid 'gEditList' object")
    for (ed in edits) x <- applyEdit(x, ed)
    x
}

getNames <- function() .Internal(rportGrid("grobnames"))

grid.get <- function(gPath, strict = FALSE, grep = FALSE, global = FALSE, allDevices = FALSE) {
    nm <- if (inherits(gPath, "gPath")) gPath$name else as.character(gPath)[1L]
    grobs <- .Internal(rportGrid("grobs"))
    matches <- list()
    for (g in grobs) {
        if ((isTRUE(grep) && grepl(nm, g$name)) || (!isTRUE(grep) && identical(g$name, nm))) {
            matches[[length(matches) + 1L]] <- g
            if (!isTRUE(global)) return(g)
        } else if (inherits(g, "gTree")) {
            found <- getGrob(g, gPath, strict = strict, grep = grep, global = global)
            if (!is.null(found)) {
                if (!isTRUE(global)) return(found)
                matches[[length(matches) + 1L]] <- found
            }
        }
    }
    if (!length(matches)) NULL
    else if (length(matches) == 1L) matches[[1L]]
    else structure(matches, class = "gList")
}

grid.edit <- function(gPath, ..., strict = FALSE, grep = FALSE, global = FALSE,
                      allDevices = FALSE, redraw = TRUE) {
    g <- grid.get(gPath, strict = strict, grep = grep, global = FALSE)
    if (is.null(g)) stop(sprintf("'gPath' (%s) not found", as.character(gPath)[1L]))
    edited <- editGrob(g, ...)
    if (redraw) grid.draw(edited)
    invisible(edited)
}

grid.gedit <- grid.edit
grid.gget <- grid.get

grid.add <- function(gPath, child, strict = FALSE, grep = FALSE, global = FALSE,
                     allDevices = FALSE, redraw = TRUE) {
    g <- grid.get(gPath, strict = strict, grep = grep, global = FALSE)
    if (is.null(g)) stop(sprintf("'gPath' (%s) not found", as.character(gPath)[1L]))
    updated <- addGrob(g, child)
    if (redraw) grid.draw(updated)
    invisible(updated)
}

grid.remove <- function(gPath, warn = TRUE, strict = FALSE, grep = FALSE,
                        global = FALSE, allDevices = FALSE, redraw = TRUE) {
    invisible(NULL)
}

grid.gremove <- grid.remove

grid.set <- function(gPath, newGrob, strict = FALSE, grep = FALSE, redraw = TRUE) {
    if (redraw) grid.draw(newGrob)
    invisible(newGrob)
}

grid.reorder <- function(gPath, order, grep = FALSE, redraw = TRUE) {
    g <- grid.get(gPath, grep = grep)
    if (is.null(g)) stop(sprintf("'gPath' (%s) not found", as.character(gPath)[1L]))
    updated <- reorderGrob(g, order)
    if (redraw) grid.draw(updated)
    invisible(updated)
}

grid.grep <- function(path, grobs = TRUE, viewports = FALSE, strict = FALSE,
                      grep = FALSE, global = FALSE, no.match = character(),
                      vpPath = FALSE, ...) {
    pat <- if (inherits(path, "path")) path$name else as.character(path)[1L]
    res <- list()
    if (isTRUE(grobs)) {
        nms <- getNames()
        hits <- if (isTRUE(grep)) nms[grepl(pat, nms)] else nms[nms == pat]
        for (h in hits) res[[length(res) + 1L]] <- gPath(h)
    }
    if (!length(res)) return(no.match)
    if (!isTRUE(global)) res[[1L]] else res
}

nestedListing <- function(x, gindent = "  ", vpindent = gindent) {
    paste(x$name, collapse = "\n")
}

pathListing <- function(x, gvpSep = " | ", gAlign = TRUE) {
    paste(x$name, collapse = "\n")
}

grobPathListing <- function(x, ...) {
    paste(x$name[x$type == "grobListing"], collapse = "\n")
}

grid.ls <- function(x = NULL, grobs = TRUE, viewports = FALSE, fullNames = FALSE,
                    recursive = TRUE, print = TRUE, flatten = TRUE, ...) {
    if (is.null(x)) {
        nms <- getNames()
        res <- list(name = nms, type = rep("grobListing", length(nms)),
                    gDepth = rep(0L, length(nms)), vpDepth = rep(0L, length(nms)),
                    gPath = rep("", length(nms)), vpPath = rep("", length(nms)))
    } else if (is.grob(x)) {
        collect <- function(g, depth = 0L) {
            out <- list(name = g$name, depth = depth)
            if (isTRUE(recursive) && inherits(g, "gTree") && length(g$children)) {
                for (ch in g$children) {
                    sub <- collect(ch, depth + 1L)
                    out$name <- c(out$name, sub$name)
                    out$depth <- c(out$depth, sub$depth)
                }
            }
            out
        }
        c0 <- collect(x)
        res <- list(name = c0$name, type = rep("grobListing", length(c0$name)),
                    gDepth = c0$depth, vpDepth = rep(0L, length(c0$name)),
                    gPath = rep("", length(c0$name)), vpPath = rep("", length(c0$name)))
    } else {
        res <- list(name = character(), type = character(),
                    gDepth = integer(), vpDepth = integer(),
                    gPath = character(), vpPath = character())
    }
    class(res) <- "flatGridListing"
    if (isTRUE(print) && length(res$name)) cat(paste(res$name, collapse = "\n"), "\n", sep = "")
    invisible(res)
}

grid.grab <- function(warn = 2, wrap = wrap.grobs, wrap.grobs = FALSE, ...) {
    grobs <- .Internal(rportGrid("grobs"))
    gTree(children = do.call(gList, grobs), ...)
}

grid.grabExpr <- function(expr, warn = 2, wrap = wrap.grobs, wrap.grobs = FALSE,
                          width = 7, height = 7, device = NULL, ...) {
    eval.parent(substitute(expr))
    grid.grab(warn = warn, wrap = wrap, wrap.grobs = wrap.grobs, ...)
}
