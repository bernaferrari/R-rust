# FUZ-OBJ-01 through 21. Print the failed validation itself, never the
# accidental return value of the assignment expression that triggered it.
set.seed(2102)
probe <- function(id, value) {
    result <- tryCatch(paste(value, collapse="|"), error=function(e) paste("error", conditionMessage(e)))
    cat(id, " ", result, "\n", sep="")
}
probe("01", { x <- 1:3; attributes(x) <- 42; "accepted" })
probe("02", { x <- 1:3; attributes(x) <- list(42); "accepted" })
probe("03-empty", { x <- 1:3; attr(x, "") <- 42; "accepted" })
probe("03-multi", { x <- 1:3; attr(x, c("a","b")) <- 42; "accepted" })
probe("04-short", names(structure(1:3, names="a")))
probe("04-long", names(structure(1:2, names=letters[1:3])))
probe("05", dim(structure(1:3, dim=c(2,2))))
probe("06", typeof(dim(structure(1:4, dim=c(2,2)))))
probe("07", is.null(attr(structure(1:3, class=character()), "class")))
probe("08", { x <- structure(1:3, .Data=4:6); x })
probe("09", { x <- 1:3; class(x) <- 42; c(typeof(attr(x,"class")), class(x)) })
probe("10", c(inherits(1L, "numeric"), inherits(1, "numeric"), inherits(matrix(1:4, 2), "matrix"),
              inherits(matrix(1:4, 2), "array"), inherits(array(1:4, c(1,2,2)), "array"),
              inherits(function() NULL, "function"), inherits(sum, "function")))
probe("10-which", inherits(matrix(1:4,2), c("matrix","array","integer","numeric"), which=TRUE))
probe("11-row", { x <- matrix(1:6,2); rownames(x) <- letters[1:3]; "accepted" })
probe("11-column", { x <- matrix(1:6,2); colnames(x) <- letters[1:2]; "accepted" })
probe("12", { x <- 1:3; dimnames(x) <- list(letters[1:3]); "accepted" })
probe("13", { x <- data.frame(a=1:3); rownames(x) <- letters[1:2]; "accepted" })
probe("14", { x <- factor(c("a","b","a")); levels(x) <- c("C","D","E"); c(levels(x), as.character(x)) })
probe("15", { x <- t(data.frame(a=1:3,b=4:6)); c(typeof(x),dim(x),rownames(x),colnames(x),as.vector(x)) })
probe("15-mixed", { x <- t(data.frame(a=1:2,b=c("a","b"))); c(typeof(x), dim(x), as.vector(x)) })
probe("16", names(attributes(data.frame(a=1:2,b=3:4))))
probe("17", attributes(pairlist(a=1,2,b=3))$names)
probe("18", { x <- rapply(list(one=1,two=list(a=2,b=3)),identity); c(names(x),x) })
probe("19", invokeRestart("noSuchRestart"))
cat("20\n")
lines <- capture.output(dput(list(alpha=letters[1:10], beta=sample(1:20,8), gamma=seq(0,1,by=0.25))))
cat(paste0(lines, "|"), sep="\n")
x <- data.frame(alpha=1:3, beta=4:6)
cat("21\n")
tryCatch({ x[,1] <- 1:2; cat("accepted\n") }, error=function(e) {
    print(conditionCall(e))
    cat(conditionMessage(e), "\n", sep="")
})
probe("05-dimnames", structure(1:4, dimnames=list("a",NULL), dim=c(2,2)))
probe("07-replace", is.null(attr(structure(structure(1:3,class="test"),class=character()), "class")))
probe("07-invalid", structure(1:3, class=42))
probe("18-filter", { x <- rapply(list(one=1,two=list(a=2,b="b")),identity,classes="numeric",deflt=0); c(names(x),x) })
probe("19-lazy", invokeRestart("noSuchRestart", stop("premature argument evaluation")))
probe("19-try", is.null(tryInvokeRestart("noSuchRestart", stop("premature argument evaluation"))))
probe("19-number", invokeRestart(20))
probe("19-missing", invokeRestart())
probe("19-null", invokeRestart(NULL))
probe("19-reorder", withRestarts(invokeRestart(13, r="foo"), foo=identity))
probe("19-many", withRestarts(invokeRestart("foo",1,2,3,4,5,6,7,8,9), foo=function(...) sum(...)))
probe("19-shadow", withRestarts({
    old <- findRestart("foo")
    withRestarts(invokeRestart(old, 3), foo=function(x) 4)
}, foo=identity))
probe("19-expired", invokeRestart(withRestarts(findRestart("foo"), foo=identity)))
x <- factor(c("a", "b"))
withCallingHandlers(x[1L] <- "c", warning=function(w) {
    print(conditionCall(w))
    invokeRestart("muffleWarning")
})
probe("21-factor", as.character(x))
`[<-.probe` <- function(x, i, value) {
    print(sys.call())
    x
}
x <- structure(1:3, class="probe")
x[stop("forced index")] <- 1L
probe("18-null", { x <- rapply(list(a=1,b=NULL), function(x) "hit"); c(names(x),x) })
probe("18-expression", { x <- rapply(expression(a=1+1,b=2),typeof,how="replace"); c(typeof(x),names(x),as.character(x)) })
probe("18-class", rapply(list(a=1,b=1L,c=factor("c")), identity, classes="integer", deflt="missing"))
probe("18-invalid", rapply(list(a=1), "identity"))

# Replacement must separate aliases, preserve nonempty S4 attributes and
# clear obsolete pairlist tags without removing the argument tags on calls.
probe("null-list", { x <- NULL; attributes(x) <- list(tag=42); c(typeof(x), length(x), attr(x,"tag")) })
probe("null-empty", { x <- NULL; attributes(x) <- list(); typeof(x) })
probe("null-null", { x <- NULL; attributes(x) <- NULL; is.null(x) })
probe("null-attr", { x <- NULL; attr(x,"a") <- 3; x })
probe("tags", {
    x <- pairlist(a=1,b=2)
    y <- x
    attributes(x) <- list(tag=1)
    c(is.null(x$a), is.null(names(x)), names(attributes(x)), names(y))
})
probe("tags-replace", {
    x <- pairlist(a=1,b=2)
    attributes(x) <- list(names=c("c","d"))
    a <- c(x$c,x$d)
    attributes(x) <- NULL
    c(a,is.null(names(x)),is.null(x$c))
})
probe("call-tags", { x <- quote(f(a=1,b=2)); attributes(x) <- NULL; names(x) })
probe("old-s4", {
    x <- asS4(structure(1L,class="Audit"))
    y <- x
    oldClass(x) <- "renamed"
    c(isS4(x),isS4(y),class(x))
})
probe("old-s4-null", { x <- asS4(1L); oldClass(x) <- NULL; isS4(x) })
probe("pair-s4", { x <- asS4(pairlist(a=1)); attributes(x) <- list(names="b"); c(isS4(x),names(x)) })
probe("formal-s4", {
    setClass("AttrAuditBox",slots=c(x="integer"))
    x <- new("AttrAuditBox",x=4L)
    y <- x
    attributes(x) <- NULL
    c(typeof(x),isS4(x),isS4(y))
})
probe("builtin-attr", { x <- sum; attr(x,"test") <- TRUE; 1 })
probe("special-attr", { x <- quote; attributes(x) <- list(test=TRUE); 1 })
probe("builtin-clear", { x <- sum; attr(x,"test") <- NULL; identical(x, sum) })
probe("env-attr", { x <- new.env(); y <- x; attr(x,"tag") <- 2; x$a <- 3; c(identical(x,y), y$a, attr(y,"tag")) })
probe("env-unclass", {
    e <- new.env(parent=emptyenv())
    alias <- e
    class(e) <- "Audit"
    msg <- tryCatch(unclass(e),error=conditionMessage)
    c(msg,class(alias),identical(alias,e))
})
probe("env-remove", {
    e <- new.env(parent=emptyenv())
    class(e) <- c("ts","Audit")
    alias <- e
    tsp(e) <- NULL
    e$a <- 4L
    c(identical(e,alias),class(alias),alias$a)
})
probe("env-empty", identical(unclass(emptyenv()),emptyenv()))
probe("external-unclass", {
    ptr <- new("externalptr")
    class(ptr) <- "Audit"
    tryCatch(unclass(ptr),error=conditionMessage)
})
probe("env-nested", {
    e <- new.env(parent=emptyenv())
    x <- list(e,e)
    y <- x
    x[[1L]]$a <- 1L
    z <- unserialize(serialize(x,NULL))
    attr(z[[1L]],"label") <- 42L
    c(identical(x,y),identical(e,y[[2L]]),y[[2L]]$a,identical(z[[1L]],z[[2L]]),
      !identical(z[[1L]],e),attr(z[[2L]],"label"))
})
