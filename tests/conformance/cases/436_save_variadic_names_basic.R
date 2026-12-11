f <- tempfile()
x <- c(1L, 2L, NA_integer_)
y <- c("a", NA_character_, "b")
save(x, y, file = f, ascii = TRUE)
rm(x, y)
print(load(f, envir = .GlobalEnv))
cat(paste(x, collapse = "|"), "\n", sep = "")
cat(paste(is.na(y), collapse = "|"), "\n", sep = "")
cat(paste(y[!is.na(y)], collapse = "|"), "\n", sep = "")

for (x in list(c(1L,2L,NA_integer_), c(TRUE,FALSE,NA), c(1.5,NaN,NA_real_), c("a","NA",NA_character_))) {
    cat(paste(x, collapse = "|"),"\n",sep="")
    dput(is.na(x))
    for (ascii in c(TRUE, FALSE)) {
        value <- unserialize(serialize(x,NULL,ascii=ascii))
        dput(is.na(value))
        cat(paste(value,collapse="|"),"\n",sep="")
    }
}
