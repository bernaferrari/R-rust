f <- tempfile()
df <- data.frame(a = 1:2, b = c("x", "y"))
save(df, file = f, ascii = TRUE)
rm(df)
cat(paste(load(f, envir = .GlobalEnv), collapse = "|"), "\n", sep = "")
cat(paste(class(df), collapse = "|"), "\n", sep = "")
cat(paste(names(df), collapse = "|"), "\n", sep = "")
cat(paste(row.names(df), collapse = "|"), "\n", sep = "")
cat(paste(df$a, collapse = "|"), "\n", sep = "")
cat(paste(as.character(df$b), collapse = "|"), "\n", sep = "")

options(useFancyQuotes=FALSE)
for(v in list(c("a","b"), 2:1, c(2,4),NULL, "a",c(NA,"x"),c(1L,NA_integer_), c("a","a"))) {
 d <- data.frame(x=1:2)
 tryCatch(withCallingHandlers({
     rownames(d)<-v
     dput(rownames(d))
     dput(attr(d,"row.names"))
 }, warning=function(w){cat("warning ",conditionMessage(w),"\n",sep="");invokeRestart("muffleWarning")}),error=function(e)cat("error ",conditionMessage(e),"\n",sep=""))
}
