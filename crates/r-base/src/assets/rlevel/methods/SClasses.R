## GNU's representation exactly — the slot-definition lattice exactly as
## methods arranges.
representation <- function(...) {
    value <- list(...)
    anames <- names(value)
    if (is.null(anames)) anames <- rep("", length(value))
    for (i in seq_along(value)) {
        ei <- value[[i]]
        if (!is.character(ei) || length(ei) != 1)
            stop(gettextf("element %d of the representation was not a single character string",
                i), domain = NA)
    }
    structure(value, class = "representation")
}



## GNU verbatim methods::is from src/library/methods/R/is.R — handles
## S3 classes, class unions, multiple inheritance, setIs() test functions,
## and classRepresentation objects.
is <- function(object, class2)
{
    class1 <- class(object)
    S3Case <- length(class1) > 1L
    if (S3Case)
        class1 <- class1[[1L]]
    if (missing(class2))
        return(extends(class1))
    stopifnot(length(class2) == 1L)
    class1Def <- getClassDef(class1)
    class2Def <- NULL
    if (!is.character(class2)) {
        class2Def <- class2
        class2 <- class2Def@className
    }
    if (is.null(class1Def))
        return(inherits(object, class2))
    if (is.null(class2Def)) {
        class2Def <- getClassDef(class2, .classDefEnv(class1Def),
                                 packageSlot(class2) %||% getPackageName(topenv(parent.frame())))
    }
    S3Case <- S3Case || (is.object(object) && !isS4(object))
    S3Case <- S3Case && (is.null(class2Def) || class2 %in% .BasicClasses ||
                         extends(class2Def, "oldClass"))
    if (S3Case)
        inherits(object, class2)
    else if (.identC(class1, class2) || .identC(class2, "ANY"))
        TRUE
    else {
        if (!is.null(contained <- class1Def@contains[[class2]]))
            contained@simple || contained@test(object)
        else if (is.null(class2Def))
            FALSE
        else if (!.identC(class(class2Def), "classRepresentation") &&
                 isClassUnion(class2Def))
            any(c(class1, names(class1Def@contains)) %in%
                names(class2Def@subclasses))
        else {
            ext <- class2Def@subclasses[[class1]]
            !is.null(ext) && (ext@simple || ext@test(object))
        }
    }
}

.rportClassDefinition <- function(name, slots, superClasses, where,
                                  package = getPackageName(where), ...) {
    makeClassRepresentation(name, slots, superClasses, where = where,
                            package = package, ...)
}

## GNU methods:::.primname via deparse(object) — returns the primitive
## name with GNU's as.double -> as.numeric canonicalization.
.primname <- function(object) {
    if (!is.primitive(object))
        stop("'R_get_primname' called on a non-primitive")
    dep <- deparse(object)[[1L]]
    f <- sub('^\\.Primitive\\("(.*)"\\)$', "\\1", dep)
    if (f == "as.double") "as.numeric" else f
}

## GNU methods:::.doSubNextCall — preserve named extra arguments when
## forwarding primitive `[` calls through callNextMethod().
.doSubNextCall <- function(call, method) {
    idrop <- match("drop", names(call))
    hasDrop <- !is.na(idrop)
    if (hasDrop) {
        drop <- call$drop
        call <- call[-idrop]
    }
    fnames <- c("", formalArgs(method))
    i <- match("...", fnames)
    if (is.na(i) || i > length(call))
        length(fnames) <- length(call)
    else {
        i <- i - 1
        length(fnames) <- i
        cnames <- if (is.null(names(call)))
            rep("", length(call) - i)
        else names(call)[-seq_len(i)]
        fnames <- c(fnames, cnames)
    }
    names(call) <- fnames
    if (hasDrop)
        call$drop <- drop
    as.call(call)
}

## GNU verbatim methods::setClass — handles ClassUnionRepresentation,
## sealed classes, completeClassDefinition, multiple superclasses,
## assignClassDef, setIs, and classGeneratorFunction.
.rportSetClass <- function(Class, representation = list(), prototype = NULL,
                           contains = character(), validity = NULL, access = list(),
                           where = topenv(parent.frame()), version = .newExternalptr(),
                           sealed = FALSE, package = getPackageName(where),
                           S3methods = FALSE, slots) {
    oldDef <- getClassDef(Class, where)
    if (is(oldDef, "classRepresentation") && oldDef@sealed)
        stop(gettextf("%s has a sealed class definition and cannot be redefined",
                      dQuote(Class)),
             domain = NA)
    if (!missing(slots)) {
        if (!missing(representation))
            stop("Argument \"representation\" cannot be used if argument \"slots\" is supplied")
        properties <- inferProperties(slots, "slot")
        classDef <- makeClassRepresentation(Class, properties, contains, prototype, package,
                                            validity, access, version, sealed, where = where)
    } else if (is(representation, "classRepresentation")) {
        classDef <- representation
        if (!(missing(prototype) && missing(contains) && missing(validity) && missing(access)
              && missing(version) && missing(package)))
            stop("only arguments 'Class' and 'where' can be supplied when argument 'representation' is a 'classRepresentation' object")
        if (length(classDef@package) == 0L)
            classDef@package <- package
    } else {
        if (is.character(representation) && length(representation) == 1L &&
            is.null(names(representation)))
            representation <- list(representation)
        slots <- nzchar(allNames(representation))
        superClasses <- c(as.character(representation[!slots]), contains)
        properties <- representation[slots]
        classDef <- makeClassRepresentation(Class, properties, superClasses, prototype, package,
                                            validity, access, version, sealed, where = where)
    }
    superClasses <- names(classDef@contains)
    classDef <- completeClassDefinition(Class, classDef, where, doExtends = FALSE)
    .uncacheClass(Class, classDef)
    if (length(superClasses) > 0L) {
        sealed <- classDef@sealed
        classDef@sealed <- FALSE
        assignClassDef(Class, classDef, where)
        badContains <- character()
        for (ext in classDef@contains) {
            class2 <- ext@superClass
            if (is(try(setIs(Class, class2, classDef = classDef, where = where)),
                   "try-error"))
                badContains <- c(badContains, class2)
            else {
                classDef <- getClassDef(Class, where = where)
                if (is.null(classDef))
                    stop(sprintf("internal error: definition of class %s not properly assigned",
                                 dQuote(Class)),
                         domain = NA)
            }
        }
        if (length(badContains)) {
            msg <- paste(.dQ(badContains), collapse = ", ")
            if (is(try(removeClass(Class, where)), "try-error"))
                stop(gettextf("error in contained classes (%s) for class %s and unable to remove definition from %s",
                              msg, dQuote(Class),
                              sQuote(getPackageName(where))),
                     domain = NA)
            if (is.null(oldDef))
                stop(gettextf("error in contained classes (%s) for class %s; class definition removed from %s",
                              msg, dQuote(Class),
                              sQuote(getPackageName(where))),
                     domain = NA)
            else if (is(try(setClass(Class, oldDef, where = where)), "try-error"))
                stop(gettextf("error in contained classes (%s) for class %s and unable to restore previous definition from %s",
                              msg, dQuote(Class),
                              sQuote(getPackageName(where))),
                     domain = NA)
            else
                stop(gettextf("error in contained classes (%s) for class %s; previous definition restored to %s",
                              msg, dQuote(Class),
                              sQuote(getPackageName(where))),
                     domain = NA)
        }
        if (length(attr(classDef@contains, "conflicts")) > 0)
            .reportSuperclassConflicts(Class, classDef@contains, where)
        .checkRequiredGenerics(Class, classDef, where)
        if (sealed) {
            classDef@sealed <- TRUE
        }
    }
    if (S3methods)
        classDef <- .setS3MethodsOn(classDef)
    assignClassDef(Class, classDef, where)
    invisible(classGeneratorFunction(classDef, where))
}

## GNU verbatim methods::new — resolves ClassDef in caller's topenv,
## allocates prototype via C_new_object, and dispatches initialize().
.rportNew <- function(Class, ..., .where = topenv(parent.frame())) {
    ClassDef <- getClass(Class, where = .where)
    value <- .Call(C_new_object, ClassDef)
    initialize(value, ...)
}

## Allocate a fresh unshared S4Object prototype on each call so in-place
## R_set_slot during makePrototypeFromClassDef never mutates .defaultPrototype.
defaultPrototype <- function() {
    x <- .defaultPrototype
    attributes(x) <- NULL
    asS4(x)
}

## Wrap `value` (an SClassExtension S4 object) in list() before combining
## with `contains` list slices so c() preserves list concatenation semantics.
`.newDirectSuperclass<-` <- function(contains, class2, superclasses2, value) {
    superclasses <- names(contains)
    if (length(superclasses2) == 0 || length(superclasses) == 0 ||
        all(is.na(match(superclasses2, superclasses))))
        contains[[class2]] <- value
    else {
        sq <- seq_along(superclasses)
        before <- (sq[match(superclasses, superclasses2, 0L) > 0L])[[1L]]
        contains <- c(contains[sq < before], list(value), contains[sq >= before])
        superclasses <- c(superclasses[sq < before], class2,
                          superclasses[sq >= before])
        names(contains) <- superclasses
    }
    contains
}

## GNU verbatim methods::isGeneric from src/library/methods/R/Methods.R.
isGeneric <- function(f, where = topenv(parent.frame()), fdef = NULL, getName = FALSE)
{
    if (is.null(fdef) && missing(where)) {
        fdef <- .getGenericFromCache(f, where)
        if (!is.null(fdef))
            return(if (getName) fdef@generic else TRUE)
    }
    if (is.null(fdef))
        fdef <- getFunction(f, where = where, mustFind = FALSE)
    if (is.null(fdef))
        return(FALSE)
    if (is.primitive(fdef)) {
        gen <- genericForBasic(.primname(fdef), mustFind = FALSE)
        return(
            if (is.function(gen) && length(names(.getMethodsTable(gen))) > 1L)
                if (getName) gen@generic else TRUE
            else FALSE)
    }
    if (!is(fdef, "genericFunction"))
        return(FALSE)
    gen <- fdef@generic
    if (missing(f) || .identC(gen, f)) {
        if (getName) gen else TRUE
    } else {
        warning(gettextf(
            "fdef appears to be a generic function, but with generic name %s instead of %s",
            sQuote(gen), sQuote(f)),
            domain = NA)
        FALSE
    }
}

## GNU verbatim methods::slotNames — handles classRepresentation objects,
## character class names, and S4/S3 instances uniformly (including S4 classes
## whose .Data part is character, such as "signature").
.rportSlotNames <- function(x) {
    if (is(x, "classRepresentation"))
        classDef <- x
    else if (is.character(x) && length(x) == 1L && !isS4(x))
        classDef <- getClassDef(x)
    else
        classDef <- getClassDef(class(x)[[1L]])
    if (is.null(classDef))
        character()
    else
        as.character(names(classDef@slots))
}

## GNU verbatim methods::validObject — checks slots, superclass validity
## methods, own validity method, test=, and complete=.
.rportValidObject <- function(object, test = FALSE, complete = FALSE) {
    Class <- class(object)
    classDef <- getClassDef(Class)
    if (is.null(classDef))
        return(TRUE)
    where <- .classEnv(classDef)
    anyStrings <- function(x) if (isTRUE(x)) character() else x
    errors <- character()
    slotTypes <- classDef@slots
    slotNames <- names(slotTypes)
    attrNames <- c(".Data", ".S3Class", names(attributes(object)))
    if (anyNA(idx <- match(slotNames, attrNames))) {
        badSlots <- is.na(idx)
        errors <-
            c(errors,
              paste("slots in class definition but not in object:",
                    paste0('"', slotNames[badSlots], '"', collapse = ", ")))
        slotTypes <- slotTypes[!badSlots]
        slotNames <- slotNames[!badSlots]
    }
    for (i in seq_along(slotTypes)) {
        classi <- slotTypes[[i]]
        classDefi <- getClassDef(classi, where = where)
        if (is.null(classDefi)) {
            errors <- c(errors,
                        paste0("undefined class for slot \"", slotNames[[i]],
                               "\" (\"", classi, "\")"))
            next
        }
        namei <- slotNames[[i]]
        sloti <- try(switch(namei,
                            .S3Class = S3Class(object),
                            slot(object, namei)
                            ), silent = TRUE)
        if (inherits(sloti, "try-error")) {
            errors <- c(errors, sloti)
            next
        }
        ok <- possibleExtends(class(sloti), classi, ClassDef2 = classDefi)
        if (isFALSE(ok)) {
            errors <- c(errors,
                        paste0("invalid object for slot \"", slotNames[[i]],
                               "\" in class \"", Class,
                               "\": got class \"", class(sloti)[[1L]],
                               "\", should be or extend class \"", classi, "\""))
            next
        }
        if (!complete)
            next
        errori <- anyStrings(Recall(sloti, TRUE, TRUE))
        if (length(errori)) {
            errori <- paste0("In slot \"", slotNames[[i]],
                             "\" of class \"", class(sloti), "\": ", errori)
            errors <- c(errors, errori)
        }
    }
    extends <- rev(classDef@contains)
    for (i in seq_along(extends)) {
        exti <- extends[[i]]
        superClass <- exti@superClass
        if (!exti@simple && !is(object, superClass))
            next
        superDef <- getClassDef(superClass)
        if (is.null(superDef)) {
            errors <- c(errors,
                        paste0("superclass \"", superClass,
                               "\" not defined in the environment of the object's class"))
            break
        }
        validityMethod <- superDef@validity
        if (is.function(validityMethod)) {
            errors <- c(errors, anyStrings(validityMethod(as(object, superClass))))
            if (length(errors))
                break
        }
    }
    validityMethod <- classDef@validity
    if (length(errors) == 0L && is.function(validityMethod)) {
        errors <- c(errors, anyStrings(validityMethod(object)))
    }
    if (length(errors)) {
        if (test)
            errors
        else {
            msg <- gettextf("invalid class %s object", dQuote(Class))
            if (length(errors) > 1L)
                stop(paste(paste0(msg, ":"),
                           paste(seq_along(errors), errors, sep = ": "),
                           collapse = "\n"), domain = NA)
            else stop(msg, ": ", errors, domain = NA)
        }
    } else {
        TRUE
    }
}
