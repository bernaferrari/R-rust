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
subset_fit <- lm(y ~ x + z, df, subset=x > 2, x=TRUE)
stopifnot(identical(rownames(subset_fit$x), as.character(3:6)),
          identical(attr(subset_fit$x,"assign"),0:2))
newdata <- data.frame(x=c(4,1),z=c(3L,2L),row.names=c("later","earlier"))
pr <- predict(m,newdata=newdata)
stopifnot(identical(names(pr),row.names(newdata)), max(abs(pr-c(1,0))) < 1e-10)
tt <- delete.response(terms(m))
dm <- model.matrix(tt,model.frame(tt,newdata))
stopifnot(identical(attr(dm,"assign"),0:2),identical(colnames(dm),colnames(m$x)),
          identical(rownames(dm),row.names(newdata)))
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
x <- c(2,5,1,4,8,3,9,7,6)
y <- c(3,1,4,6,3,6,9,6,3)
g <- factor(c("b","a","c","c","b","a","a","c","b"), levels=c("b","c","a"))
h <- factor(c("J","K","J","K","J","K","J","K","J"))
f <- lm(y ~ g + log(x + 2) + h, x=TRUE)
stopifnot(identical(colnames(f$x), c("(Intercept)", "gc", "ga", "log(x + 2)", "hK")),
          identical(attr(f$x, "assign"), c(0L,1L,1L,2L,3L)),
          identical(attr(f$x, "contrasts"), list(g="contr.treatment", h="contr.treatment")),
          identical(f$xlevels, list(g=levels(g), h=levels(h))),
          identical(unname(f$x[,2]), as.double(g=="c")),
          identical(unname(f$x[,3]), as.double(g=="a")),
          identical(unname(f$x[,4]), log(x+2)),
          identical(unname(f$x[,5]), as.double(h=="K")),
          identical(f$x, model.matrix(f)),
          max(abs(predict(f)-fitted(f))) < 1e-10)
count <- 0L
trans <- function(z) {count <<- count+1L; sqrt(z)}
m <- lm(y ~ trans(x), x=TRUE)
stopifnot(count==1L, identical(unname(m$x[,2]), sqrt(x)))
x[1] <- 16
stopifnot(lm(y~trans(x), x=TRUE)$x[1,2] == 4, count == 2L)
sub <- lm(y~g+x, subset=g!="a", x=TRUE)
stopifnot(identical(sub$xlevels$g,c("b","c")),identical(colnames(sub$x),c("(Intercept)","gc","x")))
other <- lm(y~g, contrasts=list(g="contr.sum"), x=TRUE)
stopifnot(identical(unname(other$x[,2]), c(1,-1,0,0,1,-1,-1,0,1)))
opt <- options(contrasts=c("contr.sum","contr.poly"))
s <- lm(y~g,x=TRUE)
options(opt)
stopifnot(identical(s$x,other$x))
cat("contrasts and transformations passed\n")

# Both fit wrappers label their effects from the design, not the response.
design <- cbind(1,1:6)
response <- setNames(c(1,2,5,9,3,0),letters[1:6])
for (res in list(lm.fit(design,response),lm.wfit(design,response,1:6))) {
    stopifnot(identical(names(res$coefficients), c("x1","x2")),
              identical(names(res$effects),c("x1","x2","","","","")),
              identical(names(res$fitted.values),names(response)),
              identical(names(res$qr),c("qr","qraux","pivot","tol","rank")),
              identical(class(res$qr),"qr"),identical(res$df.residual,4L))
}

# A complete numeric frame may skip filtering. Missing keys and classed
# grouping columns must still be handled before the group summaries.
data <- data.frame(v=c(2,6,1,3), k=c(2,1,2,1))
stopifnot(identical(aggregate(v~k,data,mean)$v,c(4.5,1.5)))
data$k[3] <- NA
stopifnot(identical(aggregate(data["v"],data["k"],mean)$v,c(4.5,2)))
data$k <- factor(data$k,levels=c(2,1))
stopifnot(identical(aggregate(v~k,data,mean)$v,c(2,4.5)))
