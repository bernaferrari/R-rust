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

# Binding respects column-major strides, recycling, promotion and missing cells.
m <- matrix(1:6, 2L)
stopifnot(identical(unname(rbind(m, 1.5, m)), matrix(c(1,2,1.5,1,2,3,4,1.5,3,4,5,6,1.5,5,6), 5L)),
          identical(unname(cbind(m, NA, 2.5)), matrix(c(1:6,NA,NA,2.5,2.5), 2L)),
          identical(as.vector(rbind(as.raw(c(0,2)), TRUE)), c(FALSE,TRUE,TRUE,TRUE)),
          identical(as.vector(cbind(c(NA_integer_,2L), 1+2i)), c(complex(real=NA_real_,imaginary=0),2+0i,1+2i,1+2i)))
# Exclusions form a set. Out-of-range, repeated and zero indices have no effect.
idx <- c(-4L,-2L,0L,-2L,-20L)
z <- c(a=1,b=2,c=3,d=4,e=5)
stopifnot(identical(z[idx], c(a=1,c=3,e=5)),
          identical(unname(z)[idx], c(1,3,5)),
          identical((1:5)[idx], c(1L,3L,5L)),
          identical(unname(z)[-(1:5)], numeric()),
          identical(head(z,-2), c(a=1,b=2,c=3)),
          identical(tail(z,2), c(d=4,e=5)),
          identical(abs(c(a=-2L,b=NA_integer_)),c(a=2L,b=NA_integer_)),
          identical(abs(c(FALSE,TRUE,NA)),c(0L,1L,NA_integer_)))
for (f in list(cummin,cummax,cumprod,cumsum))
    stopifnot(identical(f(c(3,NaN,2,NA,1)), c(3,NaN,NaN,NA,NA)))
stopifnot(identical(cummax(c(a=3L,b=2L,c=NA_integer_,d=5L)), c(a=3L,b=3L,c=NA_integer_,d=NA_integer_)),
          identical(cumprod(c(2L,3L,NA_integer_,5L)), c(2,6,NA,NA)))
# Negative and missing keys, holes, and ranges too wide for dense lookup.
g <- c(-3L,0L,NA_integer_,-3L,2L,0L,0L)
stopifnot(identical(as.vector(table(g)),c(2L,3L,1L)),
          identical(names(table(g)),c("-3","0","2")),
          identical(as.vector(table(g,useNA="always")),c(2L,3L,1L,1L)),
          identical(as.vector(table(g,exclude=c(0L,NA_integer_),useNA="no")),c(2L,1L)),
          identical(as.vector(table(c(NA_integer_,NA_integer_))),integer()),
          identical(as.integer(factor(c(-2147483647L,NA_integer_,2147483647L))),c(1L,NA_integer_,2L)))
keys <- rep(c(-3L,-2L,1L,2L,NA_integer_),5)
stopifnot(identical(match(keys,-2:1,nomatch=0L),rep(c(0L,1L,4L,0L,0L),5)),
          identical(match(keys,c(-2L,-2L,1L),nomatch=0L),rep(c(0L,1L,3L,0L,0L),5)))

# A miss must not prevent a method defined later from taking effect.
probe <- function(x, ...) UseMethod("probe")
probe.default <- function(x, ...) "default"
obj <- structure(1, class="late_method")
stopifnot(identical(probe(obj),"default"))
probe.late_method <- function(x, ...) "new"
stopifnot(identical(probe(obj),"new"))
head.late_method <- function(x, ...) "custom"
stopifnot(identical(head(obj), "custom"))
# Scalar defaults have the same results as explicit options.
a <- c(2,4,7,5,8,9)
b <- c(5,1,3,6,7,2)
stopifnot(identical(var(a), var(a,use="everything")),
          identical(var(c(a,NA)), NA_real_),
          identical(t.test(a), t.test(a,alternative="two.sided")),
          identical(t.test(c(a,NA))$statistic, t.test(a)$statistic),
          identical(t.test(a,b,paired=TRUE)$statistic, t.test(a-b)$statistic),
          identical(t.test(a,alternative="g")$alternative, "greater"))
fit <- lm(b ~ a)
nd <- data.frame(a=c(2,6,8))
stopifnot(identical(predict(fit,nd),predict(fit,nd,type="response",interval="none",rankdeficient="warnif")))

# Simple column slices drop singleton dimensions, leaving named matrices
# and other margins to the general path. FUN may inspect or modify a slice.
m <- matrix(1:12, 4L)
original <- m
calls <- 0L
inspect <- function(z, extra) {
    calls <<- calls + 1L
    stopifnot(is.null(dim(z)), identical(z, original[,calls]))
    z[1L] <- extra
    sum(z)
}
stopifnot(identical(apply(m,2,inspect,extra=0L),c(9L,21L,33L)),
          identical(calls,3L), identical(m,original),
          identical(apply(m,1L,sum),c(15L,18L,21L,24L)),
          identical(apply(m,2L,mean,simplify=FALSE),list(2.5,6.5,10.5)),
          identical(m[,2,drop=FALSE],matrix(5:8,4L)),
          identical(m[2,,drop=FALSE],matrix(c(2L,6L,10L),1L)),
          identical(m[FALSE,2],integer()),
          identical(m[,NA_integer_],rep(NA_integer_,4L)))
dimnames(m) <- list(letters[1:4],LETTERS[1:3])
stopifnot(identical(m[,2],c(a=5L,b=6L,c=7L,d=8L)),
          identical(apply(m,2,mean),c(A=2.5,B=6.5,C=10.5)))

# Endpoints, repeated breaks, and an irregular grid must agree with the
# half-open interval rules even when the preliminary bin estimate misses.
z <- c(NA, -1, 0, .25, .5, .75, 1, Inf)
br <- c(0, .25, .25, .75, 1)
stopifnot(identical(.bincode(z, br, TRUE, TRUE),
                    c(NA, NA, 1L, 1L, 3L, 3L, 4L, NA)),
          identical(.bincode(z, br, FALSE, TRUE),
                    c(NA, NA, 1L, 3L, 3L, 4L, 4L, NA)),
          identical(cut(z, c(0,.5,1), ordered_result=TRUE),
                    ordered(c(NA,NA,NA,1L,1L,2L,2L,NA), labels=c("(0,0.5]","(0.5,1]"))),
          identical(levels(cut(z, c(0,.5,1), labels=c("a","a"))), "a"))
v <- matrix(c(1,2,3,4,NA,6,7,8,9,10), 2)
stopifnot(identical(colMeans(v,na.rm=TRUE),c(1.5,3.5,6,7.5,9.5)),
          identical(rowSums(v,na.rm=TRUE),c(20,30)),
          identical(colSums(v),c(3,7,NA,15,19)))

# Default-method acceleration must follow current S3 lookup. Loading
# a method after the call site is warm must affect the next invocation.
x <- c(1,2,3)
stopifnot(identical(mean(x),2), identical(head(x,2),c(1,2)),
          identical(tail(x,2),c(2,3)))
local({
    head.numeric <- function(x, n, ...) 101
    tail.default <- function(x, n, ...) 102
    mean.default <- function(x, ...) 103
    stopifnot(identical(head(x,2),101), identical(tail(x,2),102),
              identical(mean(x),103))
})
hits <- 0L
stopifnot(identical(tail(x, {hits <<- hits+1L; 1}),3),
          identical(hits,1L), identical(mean(x, trim=.3),2),
          identical(mean(c(x, NA_real_),na.rm=TRUE),2))
negzero <- 1/c(Inf,-Inf,Inf)
stopifnot(identical(1/cummin(negzero),c(Inf,-Inf,Inf)),
          identical(1/cummax(negzero),c(Inf,-Inf,Inf)),
          identical(1/cumsum(-negzero),rep(Inf,3)))
a <- 1:12 / 4
b <- sin(a)
fit <- lm(b ~ a)
for(nd in list(data.frame(a=c(2,3)), data.frame(a=c(2,3),row.names=c("two","three")),
               data.frame(a=c(1,NA,3)), data.frame(a=3))) {
    stopifnot(identical(predict(fit, nd),predict(fit, nd, na.action=na.pass)))
}
knots <- c(3,1,2)
v <- c(4,2,3)
stopifnot(identical(approx(knots,v,xout=c(1,1.5,3))$y,c(2,2.5,4)),
          identical(approxfun(knots,v)(c(1,1.5,3)),c(2,2.5,4)),
          identical(approx(c(1,1,2),v,xout=c(1,2),ties=min)$y,c(2,3)))
m <- matrix(as.double(1:12),4)
stopifnot(identical(sweep(m,2,c(1,2,3),function(x,y) y),
                    matrix(rep(c(1,2,3),each=4),4)))

# Mixed-width panels exercise the diagonal and both incomplete edges.
for(n in c(48L,51L,55L)) {
    v <- matrix(seq_len(33L*n)/4, 33L, n)
    stopifnot(identical(crossprod(v), t(v) %*% v))
    ch <- chol(crossprod(v)+diag(n))
    stopifnot(all(ch[lower.tri(ch)] == 0))
}

# Whole low bytes of the fraction can be constant even when both signs
# occur. Infinities must stay separate from the missing-value buckets.
vals <- c(-Inf,-2,-.5,0,.5,2,Inf,NaN)
idx <- rep(c(7L,4L,6L,3L,5L,8L,2L,1L), 200L)
for (dec in c(FALSE,TRUE)) for (last in list(TRUE,FALSE,NA)) {
    reference <- idx
    reference[reference == 8L] <- NA_integer_
    stopifnot(identical(order(vals[idx], decreasing=dec, na.last=last),
                        order(reference, decreasing=dec, na.last=last)))
}
for (alt in c("two.sided","less","greater")) {
    # Integer and real mu select the R and scalar implementations.
    a <- seq_len(50)/3
    both <- t.test(a, mu=1, alternative=alt, conf.level=.9)
    ref <- t.test(a, mu=1L, alternative=alt, conf.level=.9)
    storage.mode(ref$null.value) <- "double"
    stopifnot(identical(both,ref))
}

# Exercise both sides of a compaction block boundary, including missing
# flags, which disappear in which() but become missing values in a subset.
mask <- rep(c(TRUE, NA, FALSE, TRUE), 33)
v <- as.double(seq_along(mask))
stopifnot(identical(which(mask), sort(c(seq.int(1L,132L,4L),seq.int(4L,132L,4L)))),
          identical(v[mask], as.vector(rbind(seq(1,132,4),NA_real_,seq(4,132,4)))+0))
zeros <- rep(c(0,-0,-0,0,-0), 4)
for (op in list(cummin,cummax)) {
    stopifnot(identical(1/op(zeros),1/zeros))
    zeros[8] <- NaN
    zeros[10] <- NA_real_
    stopifnot(identical(which(is.nan(op(zeros))),8:9),all(is.na(op(zeros)[10:20])))
    zeros <- rep(c(0,-0,-0,0,-0), 4)
}

g <- factor(c("b","a","b","a"), levels=c("a","b","c"))
d <- data.frame(v=1:4, g=g)
stopifnot(identical(d[2:4,]$g,g[2:4]),
          identical(d[rep(FALSE,4),]$g,g[FALSE]),
          identical(table(g),table(g,dnn="g")),
          identical(names(dimnames(table(named=g))),"named"))
