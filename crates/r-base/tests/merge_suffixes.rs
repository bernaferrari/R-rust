#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn merge_suffix_duplicates_and_ambiguous_keys_match_gnu() {
    let mut session = Session::new();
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
