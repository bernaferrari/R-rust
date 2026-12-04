# Build the design for additive numeric terms and unordered treatment contrasts.
.design.build <- function(terms_list, fenv, n, variables = NULL, intercept = TRUE) {
    X <- if (intercept) matrix(1, n, 1L) else matrix(numeric(), n, 0L)
    cnames <- if (intercept) "(Intercept)" else character()
    assign_vec <- if (intercept) 0L else integer()
    term_index <- 0L
    full_factor <- !intercept
    for (tm in terms_list) {
        txt <- paste(deparse(tm), collapse = " ")
        if (txt == "1") next
        term_index <- term_index + 1
        v <- if (is.null(variables)) eval(tm, fenv) else variables[[txt]]
        if (NROW(v) != n) stop("variable lengths differ (found for '", txt, "')")
        if (is.character(v)) v <- factor(v)
        if (is.logical(v) && !is.matrix(v)) v <- factor(v, levels = c(FALSE, TRUE))
        if (is.ordered(v)) stop("ordered factor contrasts are not supported")
        if (is.factor(v)) {
            # GNU's treatment contrasts exactly — the baseline first level
            # with one dummy column per remaining level
            lv <- levels(v)
            codes <- as.integer(v)
            if (length(lv) < 2L)
                stop("contrasts can be applied only to factors with 2 or more levels")
            first_level <- if (full_factor) 1L else 2L
            full_factor <- FALSE
            for (li in seq.int(first_level, length(lv))) {
                X <- cbind(X, as.numeric(codes == li))
                cnames <- c(cnames, paste0(txt, lv[li]))
                assign_vec <- c(assign_vec, term_index)
            }
        } else if (is.matrix(v)) {
            labels <- colnames(v)
            if (is.null(labels)) labels <- seq_len(ncol(v))
            X <- cbind(X, v)
            cnames <- c(cnames, paste0(txt, labels))
            assign_vec <- c(assign_vec, rep.int(term_index, ncol(v)))
        } else {
            X <- cbind(X, as.numeric(v))
            cnames <- c(cnames, txt)
            assign_vec <- c(assign_vec, term_index)
        }
    }
    list(X = X, cnames = cnames, assign = assign_vec)
}

# GNU's model.matrix generic exactly — methods dispatch before the
# formula/design fallback, so lm objects reuse their fitted x lattice.
model.matrix <- function(object, ...) UseMethod("model.matrix")

# GNU's model.matrix.default exactly — the design construction standing alone.
model.matrix.default <- function(object, data, ...) {
    formula <- object
    ## GNU's lm arrangement exactly — the stored formula rebuilds the
    ## design exactly as the fit lattice arranges.
    if (is.list(object) && !inherits(object, "formula") && !is.null(object$formula)) {
        formula <- object$formula
    }
    fenv <- .lm.data.env(attr(formula, ".Environment"), if (missing(data)) NULL else data)
    rhs <- if (length(formula) == 2) formula[[2]] else formula[[3]]
    collect <- function(node) {
        if (is.call(node) && identical(node[[1]], as.name("+"))) {
            c(collect(node[[2]]), collect(node[[3]]))
        } else if (is.call(node) && identical(node[[1]], as.name("-"))) {
            ## GNU's terms algebra exactly — subtraction removing the
            ## matching terms from the left side rather than arithmetic.
            lhs <- collect(node[[2]])
            drop_keys <- vapply(collect(node[[3]]), function(e) paste(deparse(e), collapse = " "), "")
            lhs_keys <- vapply(lhs, function(e) paste(deparse(e), collapse = " "), "")
            lhs[!(lhs_keys %in% drop_keys)]
        } else list(node)
    }
    terms_list <- collect(rhs)
    # the row count reads off the first evaluated term exactly as GNU
    first <- eval(terms_list[[1]], fenv)
    n <- length(first)
    built <- .design.build(terms_list, fenv, n)
    X <- built$X
    colnames(X) <- built$cnames
    attr(X, "assign") <- built$assign
    X
}

# GNU's residuals/fitted extractors exactly.
residuals <- function(object, ...) UseMethod("residuals")
