keys <- rep(c(NA_real_,NaN,0,-0,1,-Inf,Inf,8), 10)
tab <- c(NaN,0,NaN,NA_real_,-Inf,Inf,0,1)
stopifnot(identical(match(keys,tab,nomatch=-2L),rep(c(4L,1L,2L,2L,8L,5L,6L,-2L),10)),
          identical(match(keys,tab,incomparables=NaN)[2], NA_integer_),
          identical(match(rep(c(3L,1L,NA_integer_,9L),20),c(1L,3L,3L,NA_integer_),0L),rep(c(2L,1L,4L,0L),20)))
ids <- seq_len(1000)
csv <- paste(c("id,key",paste(ids,ids %% 20L,sep=",")),collapse="\n")
d <- read.csv(text=csv)
stopifnot(identical(d$id,ids),identical(d$key,ids %% 20L))
stopifnot(identical(read.csv(text="a,b\n001,-2\n2,+3")$b,c(-2L,3L)),
          identical(read.csv(text="a\n3\nNA")$a,c(3L,NA_integer_)))
stopifnot(identical(read.csv(text="v\n.5\nNA\n1e-2\n-1")$v, c(.5,NA_real_,.01,-1)))
dev <- binomial()$dev.resids
stopifnot(max(abs(dev(c(0,1),.25,1)-c(-2*log(.75),-2*log(.25)))) < 1e-12,
          inherits(tryCatch(dev(0:1, 1:3, 1), error=identity),"error"))
cat("workload checks passed\n")
