simpleCondition <- function(message, call = NULL) {
    class <- c("simpleCondition", "condition")
    structure(list(message=as.character(message), call = call), class=class)
}

simpleError <- function(message, call = NULL) {
    class <- c("simpleError", "error", "condition")
    structure(list(message=as.character(message), call = call), class=class)
}

simpleWarning <- function(message, call = NULL) {
    class <- c("simpleWarning", "warning", "condition")
    structure(list(message=as.character(message), call = call), class=class)
}

errorCondition <- function(message, ..., class = NULL, call = NULL)
    structure(list(message = as.character(message), call = call, ...),
              class = c(class, "error", "condition"))

conditionMessage <- function(c) UseMethod("conditionMessage")
conditionCall <- function(c) UseMethod("conditionCall")

conditionMessage.condition <- function(c) c$message
conditionCall.condition <- function(c) c$call

print.condition <- function(x, ...) {
    msg <- conditionMessage(x)
    call <- conditionCall(x)
    cl <- class(x)[1L]
    if (! is.null(call))
        cat("<", cl, " in ", deparse(call), ": ", msg, ">\n", sep="")
    else
        cat("<", cl, ": ", msg, ">\n", sep="")
    invisible(x)
}

as.character.condition <- function(x, ...) {
    msg <- conditionMessage(x)
    call <- conditionCall(x)
    cl <- class(x)[1L]
    if (! is.null(call))
        paste0(cl, " in ", deparse(call, nlines=1L), ": ", msg, "\n")
    else
        paste0(cl, ": ", msg, "\n")
}

as.character.error <- function(x, ...) {
    msg <- conditionMessage(x)
    call <- conditionCall(x)
    if (! is.null(call))
        paste0("Error in ", deparse(call, nlines=1L), ": ", msg, "\n")
    else
        paste0("Error: ", msg, "\n")
}

withCallingHandlers <- function(expr, ...) {
    handlers <- list(...)
    classes <- names(handlers)
    parentenv <- parent.frame()
    if (length(classes) != length(handlers))
        stop("condition handlers must be specified with a condition class")
    .Internal(.addCondHands(classes, handlers, parentenv, NULL, TRUE))
    expr
}

suppressWarnings <- function(expr, classes = "warning") {
    withCallingHandlers(expr,
                        warning = function(w)
                            if (inherits(w, classes))
                                tryInvokeRestart("muffleWarning"))
}

.handleSimpleError <- function(h, msg, call)
    h(simpleError(msg, call))

signalCondition <- function(cond) {
    if (! inherits(cond, "condition"))
        cond <- simpleCondition(cond)
    msg <- conditionMessage(cond)
    call <- conditionCall(cond)
    .Internal(.signalCondition(cond, msg, call))
}

## GNU base conditions.R uses nested closures so each exiting handler
## leaves its protected expression before running the handler.
tryCatch <- function(expr, ..., finally) {
    tryCatchList <- function(expr, names, parentenv, handlers) {
        nh <- length(names)
        if (nh > 1L)
            tryCatchOne(tryCatchList(expr, names[-nh], parentenv, handlers[-nh]),
                        names[nh], parentenv, handlers[[nh]])
        else if (nh == 1L)
            tryCatchOne(expr, names, parentenv, handlers[[1L]])
        else expr
    }
    tryCatchOne <- function(expr, name, parentenv, handler) {
        doTryCatch <- function(expr, name, parentenv, handler) {
            ## Register one exiting handler with the native evaluator. Its
            ## success path returns directly from tryCatchOne. Conditions
            ## return here first and invoke the handler after unwinding.
            call <- quote(.Primitive("tryCatch")(expr, condition = function(e) list(e, NULL, handler)))
            names(call)[3L] <- name
            eval(call)
        }
        value <- doTryCatch(return(expr), name, parentenv, handler)
        cond <- value[[1L]]
        ## The compiled base handler reports the failing invocation itself.
        if (!is.function(value[[3L]]))
            stop(simpleError("attempt to apply non-function", quote(value[[3L]](cond))))
        value[[3L]](cond)
    }
    if (!missing(finally)) on.exit(finally)
    handlers <- list(...)
    classes <- names(handlers)
    parentenv <- parent.frame()
    if (length(classes) != length(handlers))
        stop("condition handlers must be specified with a condition class")
    tryCatchList(expr, classes, parentenv, handlers)
}

globalCallingHandlers <- function(...) .Internal(rportGlobalHandlers(list(...)))

sys.calls <- function() .Internal(sys.calls())
sys.frames <- function() .Internal(sys.frames())

## GNU's Deprecated.R condition arrangement exactly: deprecation messages
## signal a classed warning carrying the old/new/package metadata.
.Deprecated <- function(new, package = NULL, msg,
                        old = as.character(sys.call(sys.parent()))[1L])
{
    msg <- if (missing(msg)) {
        msg <- gettextf("'%s' is deprecated.\n", old)
        if (!missing(new))
            msg <- c(msg, gettextf("Use '%s' instead.\n", new))
        c(msg,
          if (!is.null(package))
          gettextf("See help(\"Deprecated\") and help(\"%s-deprecated\").",
                   package)
          else gettext("See help(\"Deprecated\")"))
    }
    else as.character(msg)
    msg <- paste(msg, collapse = "")

    if (missing(new)) new <- NULL
    warning(warningCondition(msg, old = old, new = new, package = package,
                             class = "deprecatedWarning",
                             call = sys.call(sys.parent())))
}

packageNotFoundError <- function(package, lib.loc, call = NULL) {
    if (length(package) == 1L)
        msg <- gettextf("there is no package called %s", sQuote(package))
    else msg <- paste0(ngettext(length(package), "there is no package called",
        "there are no packages called"), " ", paste(sQuote(package), collapse = ", "))
    errorCondition(msg, package = package, lib.loc = lib.loc,
        call = call, class = "packageNotFoundError")
}

restartFormals <- function(r) formals(r$handler)

print.restart <- function(x, ...) {
    cat(paste("<restart:", x[[1L]], ">\n"))
    invisible(x)
}

suspendInterrupts <- function(expr) {
    suspended <- .Internal(interruptsSuspended())
    if (suspended)
        expr
    else {
        on.exit(.Internal(interruptsSuspended(suspended)))
        .Internal(interruptsSuspended(TRUE))
        expr
    }
}

allowInterrupts <- function(expr) {
    suspended <- .Internal(interruptsSuspended())
    if (suspended) {
        on.exit(.Internal(interruptsSuspended(suspended)))
        .Internal(interruptsSuspended(FALSE))
        expr
    }
    else expr
}

invokeRestartInteractively <- function(r) {
    if (!interactive())
        stop("not an interactive session")
    if (!isRestart(r)) {
        res <- findRestart(r)
        if (is.null(res))
            stop(gettextf("no 'restart' '%s' found", as.character(r)), domain = NA)
        r <- res
    }
    if (is.null(r$interactive)) {
        pars <- names(restartFormals(r))
        args <- NULL
        if (length(pars)) {
            cat("Enter values for restart arguments:\n\n")
            for (p in pars) {
                if (p == "...") {
                    prompt <- "... (a list): "
                    args <- c(args, eval(parse(prompt = prompt)))
                } else {
                    prompt <- paste0(p, ": ")
                    args <- c(args, list(eval(parse(prompt = prompt))))
                }
            }
        }
    } else args <- r$interactive()
    .Internal(.invokeRestart(r, args))
}
