# The first and third fields are logical lines. Fields seven and eight
# remain offsets in the original input, including the directives.
ref <- function(r) {
    s <- attr(r, "srcfile")
    cat(paste(as.integer(r),collapse=","),"@",s$filename,"\n",sep="")
}
show_refs <- function(e) {
    s <- attr(e,"srcfile")
    cat(paste(class(s),collapse=","),"@",s$filename,"/",s$original$filename,"\n",sep="")
    for(r in attr(e,"srcref")) ref(r)
    ref(attr(e,"wholeSrcref"))
}
lines <- c('#line 40 "file.R"', '1+2', '3+4')
e <- parse(text=lines,keep.source=TRUE)
show_refs(e)
s <- attr(e,"srcfile")
r <- attr(e,"srcref")
print(identical(attr(r[[1]],"srcfile"),s))
d <- getParseData(e)
cat(paste(d$token,d$line1,sep="@",collapse=","),"\n",sep="")
cat(paste(d$text,collapse="|"),"\n",sep="")
lines <- c('0', '#line 20 "a.R"', '1', '#line 100', 'b', '#line 34 "b.R"', '3')
e <- parse(text=lines,keep.source=TRUE)
show_refs(e)
r <- attr(e,"srcref")
print(identical(attr(r[[2]],"srcfile"), attr(r[[3]],"srcfile")))
print(identical(attr(r[[1]],"srcfile"), attr(r[[4]],"srcfile")$original))
show_refs(parse(text=lines,n=2L,keep.source=TRUE))
e <- parse(text=c('#line 7 "x.R"','{','1','#line 30 "y.R"','2','}'), keep.source=TRUE)
show_refs(e)
show_refs(e[[1L]])
show_refs(parse(text=c('1 +','#line 7 "a"','2'),keep.source=TRUE))
show_refs(parse(text=c(' #line 20 "x"','1','#line99 "y"','2','#line 7','3'),keep.source=TRUE))
show_refs(parse(text=c('#line 7 "a\\x2eR"','1','#line 9 "a.R"','2'),keep.source=TRUE))
show_refs(parse(text=c('"not a directive', '#line 9', 'end"', '2'),keep.source=TRUE))
for(keep in c(TRUE,FALSE)) {
    msg <- tryCatch(parse(text=c('0','#line 4 "a.R"','x + )'),keep.source=keep),error=conditionMessage)
    cat(msg,"\n",sep="")
}
