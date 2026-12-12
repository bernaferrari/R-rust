x <- c(1, NaN, NA, 0)
y <- c(NaN, NA, NaN, 3)
dput(base::pmin(x, y))
dput(base::pmin(x, y, na.rm = TRUE))
