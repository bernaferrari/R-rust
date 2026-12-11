x <- c(a=1,b=2)
dim(x) <- NULL
print(attributes(x))
x <- c(a=1,b=2)
attr(x, "dim") <- 2L
print(attributes(x))
dimnames(x) <- list(c("A","B"))
dim(x) <- dim(x)
print(attributes(x))
x <- matrix(1:4,2, dimnames=list(c("a","b"),NULL))
attr(x,"dim") <- dim(x)
print(attributes(x))
for(d in list(c(NA_integer_,2L),c(2^30,2^30,2^30),c(2^30,2^30,2^30,0), integer(), c(3.9,1.1)))print(tryCatch({ y <- integer(0); dim(y) <- d; dim(y) },error=conditionMessage))
print(tryCatch({ z <- 1:4; dim(z) <- list(2,2); z },error=conditionMessage))
