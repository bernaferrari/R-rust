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
# Integer grouping must preserve encounter order and the missing group.
g <- rowsum(c(1,2,NA_real_,4,5), c(13L,-7L,13L,2L,-7L), reorder=FALSE, na.rm=TRUE)
stopifnot(identical(rownames(g),c("13","-7","2")), identical(as.numeric(g),c(1,7,4)))
g <- suppressWarnings(rowsum(c(3,5,4), c(NA_integer_,2L,NA_integer_), reorder=FALSE))
stopifnot(identical(unname(g[,1]),c(7,5)))
dev <- binomial()$dev.resids
stopifnot(max(abs(dev(c(0,1),.25,1)-c(-2*log(.75),-2*log(.25)))) < 1e-12,
          inherits(tryCatch(dev(0:1, 1:3, 1), error=identity),"error"))
stopifnot(identical(duplicated(keys, fromLast=TRUE), c(rep(TRUE,72),c(FALSE,FALSE,TRUE,FALSE,FALSE,FALSE,FALSE,FALSE))),
          identical(match(keys, keys), rep(c(1L,2L,3L,3L,5L,6L,7L,8L),10)))
v <- rep(c(2,NA_real_,NaN,-1,0,-0,1), 400)
stopifnot(identical(order(v, na.last=NA), c(which(v == -1),which(v == 0),which(v == 1),which(v == 2))))
p <- c(11,1,9,1,3,5,7,2,1,-1,0,4,Inf)
k <- c(1L,5L,8L,13L)
stopifnot(identical(sort(p,partial=k)[k],sort(p)[k]))
loop <- function(x) {
    s <- 0
    for (i in x) s <- s + i*i
    c(s, i)
}
stopifnot(identical(loop(c(.5,-2,3)), c(13.25,3)),
          identical(loop(c(2,NA_real_,3)), c(NA_real_,3)),
          identical(loop(c(2,Inf,-.5)), c(Inf,-.5)))
xs <- c(a=1,b=4,c=9,d=16)
stopifnot(identical(vapply(xs,sqrt,0.0),sqrt(xs)),
          identical(vapply(xs,function(z) z+1,0.0),xs+1),
          identical(suppressWarnings(vapply(c(1,4,-1,9),sqrt,0.0)),c(1,2,NaN,3)))
mat <- matrix(c(0,3,0,0,4,4),3)
stopifnot(identical(as.numeric(dist(mat)),c(5,4,3)))
mat[1,1] <- NA_real_
stopifnot(max(abs(as.numeric(dist(mat))-c(sqrt(32),sqrt(32),3)))<1e-12)
for (n in c(35,64,8192)) {
    z <- sin(seq_len(n) / 7)
    stopifnot(max(Mod(fft(fft(z), inverse=TRUE)/n - z)) < 1e-10)
}
stopifnot(identical(quantile(c(1,4,3,2),names=FALSE),c(1,1.75,2.5,3.25,4)),
          identical(quantile(c(1,4,3,2),c(0.5,NA),names=FALSE),c(2.5,NA_real_)))
stopifnot(identical(read.csv(text="a,b,c\n1,2,\n3,4,5")$c,c(NA_integer_,5L)),
          identical(read.csv(text='id,v\n1,"a,b"\n2,c')$v,c("a,b","c")))
words <- c("a1", "a2", "a1", NA_character_, "b")
stopifnot(identical(match(rep(words,4),words),rep(c(1L,2L,1L,4L,5L),4)),
          identical(unique(words),words[c(1,2,4,5)]),
          identical(gsub("([0-9]+)","X",words),c("aX","aX","aX",NA_character_,"b")),
          identical(strsplit(c("_a__b_", "", "_"), "_", fixed=TRUE),
                    list(c("","a","","b"),character(),"")))
mag <- Mod(complex(real=c(3,3e200,3e-200,Inf), imaginary=c(4,4e200,4e-200,1)))
stopifnot(max(abs(mag[1:3]/c(5,5e200,5e-200)-1)) < 1e-14, is.infinite(mag[4]))
# Keep the level order, absent groups and the original dimension name.
bins <- factor(c("b","a","b",NA),levels=c("c","b","a"))
freq <- table(bins)
stopifnot(identical(dimnames(freq),list(bins=c("c","b","a"))),
          identical(as.integer(freq),c(0L,2L,1L)),
          identical(as.integer(table(bins,useNA="always")),c(0L,2L,1L,1L)))
sums <- tapply(1:4,bins,sum,default=0L)
stopifnot(identical(as.integer(sums),c(0L,4L,2L)),
          identical(dimnames(sums),list(c("c","b","a"))))
grp <- c(2L,10L,-3L,2L,0L,10L)
totals <- aggregate(list(value=1:6),list(group=grp),sum)
stopifnot(identical(totals$group,c(-3L,0L,2L,10L)),
          identical(totals$value,c(3L,5L,5L,8L)))
stopifnot(identical(type.convert(c(NA_character_,"000","-999999999","+999999999"),
                                 na.strings=character(),as.is=TRUE),
                    c(NA_integer_,0L,-999999999L,999999999L)),
          identical(read.csv(text="v\nNA\nNA")$v,c(NA,NA)))
# Numeric partial sorting, missing values and compact inputs.
stopifnot(identical(median(1:5),3L), identical(median(10:1),5.5),
          identical(median(c(2,NA,6),na.rm=TRUE),4),
          identical(median(c(6,NA,2)),NA_real_),
          identical(median(c(1,7,1,4)),2.5))
v <- c(1.2,3.4,5.6,7.8)
stopifnot(identical(v[2:4],c(3.4,5.6,7.8)), identical(v[4:3],c(7.8,5.6)),
          identical(v[4:5],c(7.8,NA_real_)))
frame <- data.frame(id=1:4, value=v)
mask <- c(TRUE,FALSE,FALSE,TRUE)
selected <- frame[mask,]
stopifnot(identical(selected$id,c(1L,4L)), identical(selected$value,c(1.2,7.8)),
          identical(row.names(selected),c("1","4")),
          identical(dim(frame[!rep(TRUE,4),]),c(0L,2L)),
          identical(frame[c(TRUE,NA,FALSE,FALSE),]$id,c(1L,NA_integer_)),
          identical(frame[c(TRUE,FALSE),]$id,c(1L,3L)),
          identical(frame[mask,1L],c(1L,4L)))
f <- factor(c("a","b","b","a"),levels=c("b","a"))
stopifnot(identical(tapply(1:4,f,mean),array(c(2.5,2.5),2L,list(c("b","a")))),
          identical(tapply(1:4,f),c(2L,1L,1L,2L)))
s <- c("a12_b33","",NA_character_,"---","z2a")
stopifnot(identical(gsub("[a-c0-9]+","!",s),c("!_!","",NA_character_,"---","z!")),
          identical(sub("[0-9]+","!",s),c("a!_b33","",NA_character_,"---","z!a")),
          identical(gsub("[a-z]",NA_character_,s),c(NA_character_,"",NA_character_,"---",NA_character_)),
          identical(lengths(strsplit(s,"_",fixed=TRUE)),c(2L,0L,1L,1L,1L)))
stopifnot(identical(names(read.csv(text="a,b,\n1,2,3")),c("a","b","X")),
          identical(names(read.csv(text=" a , b\n1,2")),c("a","b")),
          identical(read.csv(text="x,y\n1,2\n3,4")$y,c(2L,4L)))
# Defaults, explicit options, alternatives and optional prefixes.
stopifnot(identical(mean(c(1,NA,5),na.rm=TRUE),3),
          identical(mean(c(1,3,5,100),trim=0.25),4),
          identical(mean(c(1,NA,5)),NA_real_),
          identical(names(dimnames(table(f,deparse.level=0))),""),
          identical(names(dimnames(table(a=f))),"a"))
subjects <- c("abc","ab","dabc","aa","b","",NA_character_)
stopifnot(identical(grepl("^abc?",subjects),c(TRUE,TRUE,FALSE,FALSE,FALSE,FALSE,FALSE)),
          identical(grepl("^a|b",subjects),c(TRUE,TRUE,TRUE,TRUE,TRUE,FALSE,FALSE)),
          identical(grepl("^ab[cd]",subjects),c(TRUE,FALSE,FALSE,FALSE,FALSE,FALSE,FALSE)))
# Repeated low-cardinality groups and multiple response columns.
batch <- data.frame(x=1:6,y=6:1)
out <- aggregate(batch,list(group=c(3L,-1L,3L,10L,10L,3L)),mean)
stopifnot(identical(out$group,c(-1L,3L,10L)),
          identical(out$x,c(2,10/3,4.5)),identical(out$y,c(5,11/3,2.5)))
values <- c("aa","ab","aa",NA_character_,"a","zz")
stopifnot(identical(as.integer(factor(values)),c(2L,3L,2L,NA_integer_,1L,4L)))
# Exercise both sides of the short fixed-field buffer boundary.
runs <- strrep(",",c(63L,64L,65L,128L))
stopifnot(identical(lengths(strsplit(runs,",",fixed=TRUE)),c(63L,64L,65L,128L)))
cat("workload checks passed\n")
