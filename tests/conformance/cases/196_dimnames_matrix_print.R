m <- matrix(1:4, nrow = 2)
dimnames(m) <- list(c("r1", "r2"), c("c1", "c2"))
print(m)

x <- c(a=1L, b=2L)
attr(x,"dim") <- 2L
dput(attributes(x))
dim(x) <- 2L
dput(attributes(x))
names(x) <- c("x","y")
dput(attributes(x))
dput(attr(x,"names",exact=TRUE))
names(x) <- NULL
dput(attributes(x))
tryCatch({v <- 1:2; dimnames(v) <- list(c("a","b"))},
         error=function(e) cat(conditionMessage(e),"\n",sep=""))
call <- quote(f(a=1,b=2))
dput(attr(call,"names"))
dput(attr(call,"na"))
p <- pairlist(a=1,b=2)
original <- p
names(p) <- "X"
dput(p)
dput(attributes(p))
dput(p$X)
dput(original)
attr(p,"names") <- NULL
dput(names(p))
dput(p)
