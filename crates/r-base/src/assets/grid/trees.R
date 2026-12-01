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
