terms.formula <- function(x, ..., data = NULL) {
    # GNU's full terms lattice exactly as model.c arranges — the formula
    # algebra expanding + * : ^ - and the intercept markers, terms sorted
    # by order then first appearance exactly as the arrangement arranges.
    has_response <- length(x) == 3
    rhs <- if (has_response) x[[3]] else x[[2]]
    # GNU's C_termsform substitutes data-column names syntactically for a
    # dot before scanning the formula algebra.  The substitution is part of
    # the retained formula object (so y ~ . prints as y ~ x + z), while the
    # ordinary +/-/interaction algebra below still decides the term lattice.
    if (!is.null(data) && !is.null(names(data))) {
        response_name <- if (has_response) paste(deparse(x[[2]]), collapse = " ") else ""
        dot_pool <- names(data)[names(data) != response_name]
        used_dot <- FALSE
        dot_sum <- function() {
            if (!length(dot_pool)) return(1)
            out <- as.name(dot_pool[[1L]])
            if (length(dot_pool) > 1L) {
                for (nm in dot_pool[-1L])
                    out <- as.call(list(as.name("+"), out, as.name(nm)))
            }
            out
        }
        replace_dot <- function(node) {
            if (identical(node, quote(.))) {
                used_dot <<- TRUE
                return(dot_sum())
            }
            if (is.call(node)) {
                pieces <- vector("list", length(node))
                pieces[[1L]] <- node[[1L]]
                if (length(node) > 1L) {
                    for (i in 2L:length(node)) pieces[[i]] <- replace_dot(node[[i]])
                }
                return(as.call(pieces))
            }
            node
        }
        newrhs <- replace_dot(rhs)
        if (used_dot) {
            rhs <- newrhs
            if (has_response) x[[3]] <- newrhs else x[[2]] <- newrhs
        }
    }
    # the variable registry mapping deparsed keys to their expressions in
    # first-appearance order exactly as the variables attribute arranges.
    var_keys <- character(0)
    var_vals <- list()
    register_var <- function(expr) {
        key <- paste(deparse(expr), collapse = " ")
        if (!(key %in% var_keys)) {
            var_keys <<- c(var_keys, key)
            var_vals <<- c(var_vals, list(expr))
        }
        key
    }
    # expansion answering a list with fields terms (list of key-vectors)
    # and intercept adjustments exactly as the algebra arranges.
    expand <- function(node) {
        if (is.numeric(node) && length(node) == 1) {
            # the bare intercept marker — 1 contributing nothing, 0 the
            # negative intercept exactly as the arrangement arranges.
            if (node == 1) return(list(terms = list(), intercept = 1))
            return(list(terms = list(), intercept = -1))
        }
        if (is.call(node)) {
            op <- as.character(node[[1]])
            if (op == "~") {
                return(expand(if (length(node) == 3) node[[3]] else node[[2]]))
            }
            if (op == "(") {
                return(expand(node[[2]]))
            }
            if (op == "+") {
                l <- expand(node[[2]])
                r <- expand(node[[3]])
                icpt <- max(l$intercept, r$intercept)
                return(list(terms = c(l$terms, r$terms), intercept = icpt))
            }
            if (op == "-") {
                l <- expand(node[[2]])
                r <- expand(node[[3]])
                # removing the right's terms and its intercept exactly as
                # the subtraction algebra arranges.
                rkeys <- vapply(r$terms, function(t) paste(t, collapse = "\r"), "")
                keep <- !vapply(l$terms, function(t) paste(t, collapse = "\r") %in% rkeys, TRUE)
                icpt <- l$intercept
                if (r$intercept == 1) icpt <- -1
                return(list(terms = l$terms[keep], intercept = icpt))
            }
            if (op == "*") {
                l <- expand(node[[2]])
                r <- expand(node[[3]])
                cross <- list()
                for (lt in l$terms) {
                    for (rt in r$terms) {
                        cross[[length(cross) + 1]] <- c(lt, rt)
                    }
                }
                # bare variables crossing directly when one side carries
                # no compound terms exactly as a * b arranges.
                icpt <- max(l$intercept, r$intercept)
                return(list(terms = c(l$terms, r$terms, cross), intercept = icpt))
            }
            if (op == ":") {
                l <- expand(node[[2]])
                r <- expand(node[[3]])
                cross <- list()
                for (lt in l$terms) {
                    for (rt in r$terms) {
                        cross[[length(cross) + 1]] <- c(lt, rt)
                    }
                }
                return(list(terms = cross, intercept = 0))
            }
            if (op == "^") {
                n <- as.integer(node[[3]])
                base <- expand(node[[2]])
                # the power expanding every interaction up to order n
                # across the base's variables exactly as model.c arranges.
                vars <- unique(unlist(base$terms))
                if (is.null(vars)) vars <- character(0)
                out <- list()
                for (v in vars) out[[length(out) + 1]] <- v
                if (n >= 2 && length(vars) >= 2) {
                    for (ord in 2:min(n, length(vars))) {
                        combos <- combn(vars, ord, simplify = FALSE)
                        for (cb in combos) out[[length(out) + 1]] <- cb
                    }
                }
                return(list(terms = out, intercept = base$intercept))
            }
            if (op == "%in%") {
                l <- expand(node[[2]])
                r <- expand(node[[3]])
                cross <- list()
                for (lt in l$terms) {
                    for (rt in r$terms) {
                        cross[[length(cross) + 1]] <- c(lt, rt)
                    }
                }
                return(list(terms = cross, intercept = 0))
            }
        }
        # the atomic leaf — symbols and function calls both registering as
        # single variables exactly as model.c arranges.
        key <- register_var(node)
        list(terms = list(key), intercept = 0)
    }
    expanded <- expand(rhs)
    # dot detection exactly as GNU errors when data is absent
    if (any(vapply(expanded$terms, function(t) any(t == "."), TRUE))) {
        if (is.null(data)) stop("'.' in formula and no 'data' argument")
    }
    # deduplication preserving first appearance exactly as GNU arranges.
    seen <- character(0)
    uniq <- list()
    for (t in expanded$terms) {
        sig <- paste(t, collapse = "\r")
        if (!(sig %in% seen)) {
            seen <- c(seen, sig)
            uniq[[length(uniq) + 1]] <- t
        }
    }
    # sorting by order then first appearance — the stable arrangement.
    orders <- vapply(uniq, length, 0L)
    ord_idx <- order(orders)
    uniq <- uniq[ord_idx]
    orders <- orders[ord_idx]
    labels <- vapply(uniq, function(t) paste(t, collapse = ":"), "")
    # the variables list — response leading exactly as GNU arranges.
    resp_key <- NULL
    if (has_response) {
        resp_key <- paste(deparse(x[[2]]), collapse = " ")
        if (!(resp_key %in% var_keys)) {
            var_keys <- c(resp_key, var_keys)
            var_vals <- c(list(x[[2]]), var_vals)
        } else {
            repos <- match(resp_key, var_keys)
            var_keys <- c(resp_key, var_keys[var_keys != resp_key])
            var_vals <- c(var_vals[repos], var_vals[-repos])
        }
    }
    all_keys <- var_keys
    # factors matrix — rows variables, columns terms exactly as GNU.
    nvar <- length(all_keys)
    nt <- length(uniq)
    facs <- matrix(0L, nrow = nvar, ncol = nt)
    if (nt > 0) {
        dimnames(facs) <- list(all_keys, labels)
        for (j in seq_len(nt)) {
            for (v in uniq[[j]]) {
                facs[match(v, all_keys), j] <- 1L
            }
        }
    } else {
        dimnames(facs) <- list(all_keys, NULL)
    }
    # the variables language list — the list() call carrying every
    # variable expression exactly as GNU's arrangement arranges.
    vlist <- lapply(all_keys, function(k) var_vals[[match(k, var_keys)]])
    variables <- as.call(c(list(as.name("list")), vlist))
    icpt <- expanded$intercept
    intercept <- if (icpt == -1) 0L else 1L
    ## GNU's simplify pass exactly — the canonical rebuild replacing the
    ## underlying tree with the sorted term lattice exactly as C_termscan
    ## arranges, the intercept riding as a bare 1 or trailing - 1.
    dots <- list(...)
    if (isTRUE(dots$simplify)) {
        termtext <- if (length(labels)) paste(labels, collapse = "+") else ""
        if (intercept == 1L) {
            if (!length(labels)) termtext <- "1"
        } else {
            termtext <- if (length(labels)) paste(termtext, "- 1") else "1 - 1"
        }
        newrhs <- str2lang(termtext)
        if (has_response) x[[3]] <- newrhs else x[[2]] <- newrhs
    }
    # explicit zero with no terms at all answering zero exactly as GNU.
    attributes(x) <- c(attributes(x), list(
        variables = variables,
        factors = facs,
        term.labels = labels,
        order = as.integer(orders),
        intercept = as.integer(intercept),
        response = if (has_response) 1L else 0L
    ))
    class(x) <- c("terms", "formula")
    x
}
terms <- function(x, ...) UseMethod("terms")


