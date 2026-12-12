f <- factor(c("y", "x", NA, "y"), levels = c("x", "y", "z"))
dput(base::split(1:4, f, drop = FALSE))
