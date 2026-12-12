x <- matrix(c(1, 9, 11, 3), 2)
ft <- fisher.test(x)
cat(sprintf("%.6e", ft$p.value), "\n", sep = "")
cat(ft$method, "\n", sep = "")
cat(class(ft), "\n", sep = "")
x2 <- matrix(1:4, 2)
cat(fisher.test(x2)$p.value, "\n", sep = "")

# PR 644 reaches more than 50,000 partial tables by direct enumeration.
wide <- matrix(c(2,2,4,8,6,0,1,1,7,8,1,3,1,3,7,4,2,2,2,
                 1,1,0,0,0,0,0,1,1,2,0,1,1,0,2,1,0,0,0), ncol=2)
dense <- matrix(c(9,6,10,9,6,10,5,4,10), nrow=3)
for (tab in list(wide,t(wide),dense,diag(1:3),cbind(0,c(0,0,0,1)))) {
    cat(sprintf("%.11g", fisher.test(tab)$p.value), "\n", sep="")
}
cat(sprintf("%.11g",fisher.test(dense, hybrid=TRUE)$p.value), "\n", sep="")
# PR 4688 rejects a mixed-radix key beyond the signed integer range.
large <- cbind(c(2121,100,27,0),c(4700,216,67,0),c(6234,2461,502,14))
tryCatch(fisher.test(large,workspace=2000000),
         error=function(e)cat(conditionMessage(e),"\n",sep=""))
tryCatch(fisher.test(dense,workspace=10),
         error=function(e)cat(conditionMessage(e),"\n",sep=""))
