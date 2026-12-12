x <- matrix(c(NA, 2, 3, 4), 2L, dimnames = list(c("a", "b"), NULL))
dput(base::rowSums(x))
dput(base::rowSums(x, na.rm = TRUE))
