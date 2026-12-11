cat(paste(all.vars(y ~ x + z), collapse = ","), "\n", sep = "")
cat(paste(all.names(y ~ x + z), collapse = ","), "\n", sep = "")

# Base helper dispatch, missing arguments, names and validation.
probe <- function(tag, expr) {
    cat(tag, ": ", sep = "")
    tryCatch(dput(expr), error = function(e) cat("ERROR ", conditionMessage(e), "\n", sep = ""))
}
probe("names", all.names(quote(f(, 1))))
probe("vars", all.vars(quote(f(, 1))))
probe("nested", all.vars(expression(f(, x), x + y)))
strings <- c("a'b", "a$bc", 'a"b', "")
for (type in c("sh", "csh", "cmd", "cmd2"))
    probe(type, shQuote(strings, type = type))

tc <- textConnection(c("x <- 'a;b'; y <- 2", "z <- 3"))
for (i in 1:3) probe("parse", parse(tc, n = 1, keep.source = FALSE))
close(tc)
probe("labels", labels(matrix(1:6, 2)))
probe("labels", labels(matrix(1:4, 2, dimnames = list(c("a", "b"), NULL))))
a <- 42
probe("mget", mget("a", pos = 1))
probe("unique", make.unique(1:3))
probe("sep", make.unique(c("a", "a"), sep = 1))
probe("inverse", inverse.rle(rle(c(a = 1, b = 2, b = 2))))
probe("invalid", inverse.rle(list(lengths = c(1L, 2L), values = 1)))
probe("trim", strtrim("a\tb", 2))
helper <- function(fn, descend) match.fun(fn, descend)(1:5)
probe("descend", local({sum <- 42L; helper("sum", TRUE)}))
probe("no descend", local({sum <- 42L; helper("sum", FALSE)}))
