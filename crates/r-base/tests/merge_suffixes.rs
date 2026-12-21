#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn merge_suffix_duplicates_and_ambiguous_keys_match_gnu() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"d1 <- data.frame(a = 1:3, b = 1:3, b.x = 3:1)
d2 <- data.frame(a = 1:3, b = 101:103)
op <- options(warn=2)
z <- tryCatch(merge(d1,d2,by='a'), error=function(e) conditionMessage(e))
cat('err1',z,'\n')
m <- merge(d1,d2,by='a',suffixes=c('','.y'))
cat('ok names',paste(names(m),collapse=','),'\n')
z <- tryCatch(merge(d1,d2,by='a',suffixes=c('.z','.z')), error=function(e) conditionMessage(e))
cat('err2',z,'\n')
options(op)
x <- expand.grid(x=1:2,y=1:2)
y <- data.frame(x=c(1,2,1,2),y=c(1,1,2,2),z=c(5040,128,1123,3709))
m <- merge(x,y,all=TRUE)
cat('natural names',paste(names(m),collapse=','),'rows',nrow(m),'\n')
names(y)[3] <- 'x'
z <- tryCatch(merge(x,y,all=TRUE), error=function(e) conditionMessage(e))
cat('err3',z,'\n')
a.factor <- as.factor(rep(letters[1:2], 2))
b.factor <- as.factor(rep(c(1:2), each = 2))
y <- cbind(aa = as.character(a.factor), bb = b.factor)
data1 <- data.frame(a.factor, b.factor, y = NA)
data1$y <- y
data1 <- subset(data1, !((a.factor == "b") & (b.factor == 2)))
factorial.data <- data.frame(a.factor, b.factor, row = 1:length(b.factor))
ans <- merge(factorial.data, data1, by = c("a.factor", "b.factor"), all.x = TRUE)
cat('matrixcol', typeof(ans[['y']]), paste(dim(ans[['y']]),collapse=','), paste(is.na(ans[['y']][4,]),collapse=','), '\n')
"#,
        )
        .expect("merge suffix probe");
    assert_eq!(
        output,
        concat!(
            "err1 (converted from warning) column name ‘b.x’ is duplicated in the result \n",
            "ok names a,b,b.x,b.y \n",
            "err2 (converted from warning) column name ‘b.z’ is duplicated in the result \n",
            "natural names x,y,z rows 4 \n",
            "err3 'by' must specify a uniquely valid column \n",
            "matrixcol character 4,2 TRUE,TRUE \n",
        )
    );
}

#[test]
fn merge_resolves_each_side_before_suffixing_non_key_columns() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
x <- data.frame(key=c("a","b"),right=11:12,value=1:2,row.names=c("A","B"))
y <- data.frame(right=c("b","c"),key=21:22,value=3:4,row.names=c("B","C"))
out <- merge(x,y,by.x="key",by.y="right",all=TRUE)
stopifnot(identical(names(out),c("key","right","value.x","key.y","value.y")),
          identical(out$key,c("a","b","c")),
          identical(out$key.y,c(NA_integer_,21L,22L)),
          identical(out,merge(x,y,by.x=1L,by.y=1,all=TRUE)),
          identical(out,merge(x,y,by=c(TRUE,FALSE,FALSE),all=TRUE)),
          identical(merge(x,y,by="row.names",all=TRUE)$Row.names,c("A","B","C")),
          identical(nrow(merge(x,y,by=NULL)),4L))
dups <- suppressWarnings(merge(x,y,by.x="key",by.y="right",no.dups=FALSE))
stopifnot(identical(names(dups),c("key","right","value.x","key","value.y")))
err <- tryCatch(merge(x,y,by.x="key",by.y=c("right","key")),error=conditionMessage)
stopifnot(identical(err,"'by.x' and 'by.y' specify different numbers of columns"))
"#,
        )
        .unwrap();
}

#[test]
fn numeric_join_retains_exact_keys_and_duplicate_order() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
# Numeric matching must distinguish adjacent doubles and coalesce signed zero.
a <- data.frame(k=c(1,1+.Machine$double.eps,-0,3,3),i=1:5)
b <- data.frame(k=c(0,1,3,3,4),j=1:5)
m <- merge(a,b,by="k")
stopifnot(nrow(m)==6L, identical(m$i,c(3L,1L,4L,4L,5L,5L)),
          identical(m$j,c(1L,2L,3L,4L,3L,4L)))
o <- merge(a,b,by="k",all=TRUE)
stopifnot(nrow(o)==8L,is.na(o$j[3L]),is.na(o$i[8L]))
d <- data.frame(k=c(1,2,3), n=1:3)
stopifnot(identical(merge(d,d,by="k",incomparables=2)$k,c(1,3)))
"#,
        )
        .unwrap();
}
