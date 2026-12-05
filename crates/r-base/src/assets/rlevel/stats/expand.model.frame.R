# GNU's expand.model.frame exactly — the new-term evaluation exactly as
# the arrangement arranges.
expand.model.frame <- function(model, extras,
                               envir=environment(formula(model)),
                               na.expand=FALSE)
{
    cl <- getCall(model)

    ## don't use model$call$formula -- it might be a variable name
    f <- formula(model)

    # new formula (there must be a better way...)
    ff <- foo ~ bar + baz
    gg <- if(is.call(extras))
              extras
          else
              str2lang(paste("~", paste(extras, collapse="+")))
    ff[[2L]] <- f[[2L]]
    ff[[3L]][[2L]] <- f[[3L]]
    ff[[3L]][[3L]] <- gg[[2L]]
    environment(ff) <- envir

    if (!na.expand){
        rval <- eval(call("model.frame", ff, data = cl$data, subset = cl$subset,
                          na.action = cl$na.action), envir)
    } else {
        rval <- eval(call("model.frame", ff, data = cl$data, subset = cl$subset,
                          na.action = I), envir)
        oldmf <- model.frame(model)
        keep <- match(rownames(oldmf), rownames(rval))
        rval <- rval[keep, ]
        class(rval) <- "data.frame" # drop "AsIs"
    }

    return(rval)
}
