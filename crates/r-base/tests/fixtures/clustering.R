x <- matrix(c(1,2,4,8,9,10,1,2,3,7,9,8),ncol=2)
for (method in c("Hartigan-Wong","Lloyd","Forgy","MacQueen")) {
    z <- kmeans(x, x[c(1,2),], algorithm=method)
    print(z$cluster)
    print(z$centers)
    print(z$withinss)
    print(z$iter)
}
print(as.numeric(summary(c(1+2i,3+4i,NA),polar=FALSE)))
for(x in list(quote({a;b}),quote((x)),quote(if(x)y),quote(a+b),quote(f()),quote(function()1))) print(c(mode(x),storage.mode(x)))
