x <- c(1,2,4,5,6,7)
z <- c(8L,3L,4L,1L,6L,7L)
y <- 3 + x - 2*z
df <- data.frame(z=z, x=x, y=y)
m <- lm(y ~ x + z, df, x=TRUE, y=TRUE)
stopifnot(identical(colnames(m$x), c("(Intercept)","x","z")),
          identical(attr(m$x,"assign"),0:2),
          identical(unname(m$x[,2]), x),
          identical(unname(m$x[,3]), as.double(z)),
          identical(rownames(m$x), names(m$y)),
          identical(m$x,model.matrix(m)),
          identical(attr(m$terms, "variables"),quote(list(y,x,z))),
          identical(attr(m$terms, "predvars"),quote(list(y,x,z))),
          identical(attr(m$terms,"dataClasses"),c(y="numeric",x="numeric",z="numeric")),
          identical(m$xlevels,structure(list(), names=character())),
          identical(environment(m$terms),environment()),
          max(abs(coef(m)-c(3,1,-2)))<1e-10)
df$x[3] <- NA
b <- lm(y ~ x + z, df, na.action=na.exclude)
stopifnot(length(b$residuals)==5L,is.na(residuals(b)[3]), nrow(m$model)==6L)
df$x[3] <- 9
stopifnot(lm(y ~ x + z, df, x=TRUE)$x[3,2]==9, m$x[3,2]==4)
named <- df
row.names(named) <- letters[1:6]
stopifnot(identical(rownames(model.matrix(lm(y~x, named))),letters[1:6]))
g <- factor(rep(c("a","b"),3))
stopifnot(identical(lm(y~x+g)$xlevels$g,c("a","b")))
count <- 0L
handle <- function(d) { count <<- count + 1L; d }
f <- lm(y ~ x, na.action=handle)
stopifnot(count==1L,identical(attr(terms(y~x+x),"term.labels"),"x"))
stopifnot(identical(deparse(quote(x)),deparse(quote(x),control=c("keepNA","keepInteger","niceNames","showAttributes"))))
w <- c(1,2,3,2,2,1)
off <- x / 2
weighted <- lm(y ~ x + z, weights=w, offset=off, x=TRUE)
stopifnot(identical(weighted$x, m$x), identical(weighted$weights, w),
          identical(weighted$offset, off), identical(weighted$xlevels, m$xlevels),
          max(abs(coef(weighted)-c(3,0.5,-2))) < 1e-10)
both <- lm.fit(m$x, cbind(y, 2*y))
stopifnot(max(abs(both$coefficients-cbind(coef(m),2*coef(m)))) < 1e-10,
          max(abs(both$residuals)) < 1e-10)
cat("model checks passed\n")
