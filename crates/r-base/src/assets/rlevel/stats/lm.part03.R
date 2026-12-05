# GNU's model.frame.lm exactly as lm.R arranges — the stored call
# reconstructing the model frame evaluation with the fitted terms,
# environment reading off the terms lattice exactly as the arrangement.
model.frame.lm <- function(formula, ...)
{
    dots <- list(...)
    nargs <- dots[match(c("data", "na.action", "subset"), names(dots), 0)]
    if (length(nargs) || is.null(formula$model)) {
        fcall <- formula$call
        ## GNU's call reconstruction exactly — head model.frame, the
        ## fitted terms as formula, the original call's data/subset/
        ## weights/na.action/offset expressions carried forward
        ## unevaluated, arranged through as.call exactly as the pairlist
        ## lattice arranges.
        pieces <- list(as.name("model.frame"))
        pieces$formula <- terms(formula)
        ## the original call's extras carrying forward unevaluated exactly
        ## as GNU's index selection arranges — dollar access answering
        ## NULL for absent entries.
        if (!is.null(fcall$data)) pieces$data <- fcall$data
        if (!is.null(fcall$subset)) pieces$subset <- fcall$subset
        if (!is.null(fcall$weights)) pieces$weights <- fcall$weights
        if (!is.null(fcall$na.action)) pieces$na.action <- fcall$na.action
        if (!is.null(fcall$offset)) pieces$offset <- fcall$offset
        pieces$drop.unused.levels <- TRUE
        pieces$xlev <- formula$xlevels
        if (length(nargs)) {
            for (nm in names(nargs)) pieces[[nm]] <- nargs[[nm]]
        }
        fcall <- as.call(pieces)
        env <- environment(formula$terms)
        if (is.null(env)) env <- parent.frame()
        eval(fcall, env)
    }
    else formula$model
}

