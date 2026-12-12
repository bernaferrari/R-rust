dput(base::vapply(list(a = 1L, b = 2L), function(x) c(x, x * 2L),
                  c(value = 0L, twice = 0L)))
