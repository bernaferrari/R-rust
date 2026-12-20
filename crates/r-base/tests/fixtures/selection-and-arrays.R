# Both the ordered walk and the bisection must cross *all* repeated breaks.
b <- c(0, 1, 1, 2)
q <- c(-Inf, 0, 1, 1.5, 2, Inf)
for (i in list(1:6, c(5L,2L,3L,4L,6L,1L))) {
    stopifnot(identical(findInterval(q[i], b), c(0L,1L,3L,3L,4L,4L)[i]),
              identical(findInterval(q[i], b, left.open=TRUE), c(0L,0L,1L,3L,3L,4L)[i]),
              identical(findInterval(q[i], b, rightmost.closed=TRUE), c(0L,1L,3L,3L,3L,4L)[i]),
              identical(findInterval(q[i], b, all.inside=TRUE), c(1L,1L,3L,3L,3L,3L)[i]))
}
stopifnot(identical(findInterval(c(NA_real_,NaN,0.5), b),c(NA_integer_,NA_integer_,1L)),
          identical(which(c(a=TRUE,b=NA,c=FALSE,d=TRUE)), c(a=1L,d=4L)))

# Exercise radix passes with ties across signed zeros and infinities.
v <- rep(c(3,-0,0,Inf,-Inf),300)
stopifnot(identical(rank(v),rep(c(1050.5,600.5,600.5,1350.5,150.5),300)),
          identical(rank(v,ties.method="min"),rep(c(901L,301L,301L,1201L,1L),300)),
          identical(rank(rep(c(2L,1L,1L),500),ties.method="max"),rep(c(1500L,1000L,1000L),500)),
          identical(rank(c(a=NA,b=1,c=1),na.last="keep"),c(a=NA_real_,b=1.5,c=1.5)))

a <- array(as.double(1:24), c(2,3,4), dimnames=list(c("a","b"),NULL,letters[1:4]))
p <- aperm(a,c(3,1,2))
stopifnot(identical(aperm(p,c(2,3,1)),a),
          identical(as.vector(p)[1:5],c(1,7,13,19,2)),
          identical(dim(aperm(a,c(3,1,2),resize=FALSE)),dim(a)),
          identical(dim(aperm(array(logical(),c(2,0,3)))),c(3L,0L,2L)),
          identical(aperm(matrix(c(TRUE,FALSE,NA,TRUE),2)),matrix(c(TRUE,NA,FALSE,TRUE),2)))

# Plain frames may take the direct path irrespective of column count.
d <- data.frame(x=sin(1:6),y=11:16)
calls <- 0L
s <- d[{calls <- calls+1L; 1:3},,drop=FALSE]
stopifnot(calls==1L,identical(s$x,d$x[1:3]),identical(s$y,11:13),
          identical(.row_names_info(s,0L),c(NA_integer_,3L)),
          identical(.row_names_info(d[1:2,],0L),1:2),
          identical(.row_names_info(d[c(2L,4L),],0L),c(2L,4L)),
          identical(rownames(d[c(2L,2L),]),c("2","2.1")),
          identical(d[c(1L,NA_integer_),]$y,c(11L,NA_integer_)))
d$z <- d$x
attr(d,"origin") <- "source"
stopifnot(identical(attr(d[d$y>12,],"origin"),"source"),
          identical(attr(d[1:3,],"origin"),"source"))
v <- structure(1.5,names="a",origin="source")
stopifnot(is.null(attr(v[TRUE],"origin")),identical(v[TRUE],c(a=1.5)))

# A shared, centered copy must not change x or discard column labels.
x <- cbind(a=sin(1:30), b=cos(1:30), c=as.double(1:30))
original <- x + 0
stopifnot(identical(cor(x),cor(x,x)),identical(cov(x),cov(x,x)),
          identical(x,original),identical(dimnames(cor(x)),list(colnames(x),colnames(x))))
constant <- suppressWarnings(cor(cbind(1:5,rep(2,5))))
stopifnot(is.na(constant[1,2]), identical(diag(constant),c(1,1)))
x[3,2] <- NA_real_
stopifnot(is.na(cor(x)[1,2]),cor(x)[2,2]==1, is.finite(cor(x,use="complete.obs")[1,2]))
stopifnot(identical(cumsum(c(a=0.5,b=1,c=NA_real_,d=2)), c(a=0.5,b=1.5,c=NA_real_,d=NA_real_)),
          identical(cumsum(c(1L,2L,NA_integer_)),c(1L,3L,NA_integer_)))

# Four target columns per reflector, a tail, and a dependent column.
u <- matrix(sin((1:240)^2),30,8)
u[,4] <- u[,1]
fit <- qr(u)
stopifnot(fit$rank == 7L, fit$pivot[8] == 4L,
          max(abs(qr.Q(fit) %*% qr.R(fit) - u[,fit$pivot])) < 1e-12,
          identical(aperm(u,1:2),u),identical(aperm(u),t(u)))

# Complete columns share a divisor. Missing data require individual counts.
m <- matrix(sin(1:60),20,dimnames=list(NULL,c("a","b","c")))
for (v in list(m, m[1,,drop=FALSE], replace(m, c(2L,3L,31L),NA_real_))) {
    z <- scale(v,center=FALSE)
    ref <- apply(v,2,function(col) {
        col <- col[!is.na(col)]
        sqrt(sum(col^2)/max(1,length(col)-1L))
    })
    stopifnot(identical(attr(z,"scaled:scale"),ref),identical(dimnames(z),dimnames(v)))
}
a <- matrix(as.double(1:153),17)
b <- matrix(as.double(1:63),9)
stopifnot(identical(a %*% b, t(crossprod(b, t(a)))))
