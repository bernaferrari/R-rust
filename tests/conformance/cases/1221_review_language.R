cat(paste(class(getRversion()), collapse = ","), getRversion() >= "4.0.0", "\n")
cat(paste(as.character(numeric_version(c("1-20", "2.3", NA))), collapse = ","), "\n")
cat(paste(numeric_version(c("1.9", "1.10", "2", NA)) >= package_version("1.10"),
          collapse = ","), "\n")
cat(numeric_version("1.2.0") == "1.2", "\n")
cat(identical(evalq(baseenv(), new.env(parent = baseenv())), baseenv()), "\n")
cat(local({ .GlobalEnv <- 42; identical(globalenv(), parent.env(environment())) }),
    local({ R.version <- 42; is.list(R.Version()) }), "\n")

cat(identical(0, -0), identical(0, -0, num.eq = FALSE),
    identical(list(0), list(-0), FALSE), "\n")
cat(identical(NaN, -NaN), identical(NaN, -NaN, single.NA = FALSE),
    identical(NA_real_, NaN), "\n")
a <- structure(1, one = 1, two = 2)
b <- structure(1, two = 2, one = 1)
cat(identical(a, b), identical(a, b, attrib.as.set = FALSE), "\n")
f <- local(function(x) x)
g <- local(function(x) x)
cat(identical(f, g), identical(f, g, ignore.environment = TRUE),
    identical(new.env(), new.env()), "\n")

d <- data.frame(x = c(1, 1, 1, 1), y = c("a", "a", "b", "a"),
                row.names = letters[1:4])
cat(paste(row.names(unique(d)), collapse = ","), paste(row.names(unique(d, fromLast = TRUE)), collapse = ","), "\n")
cat(paste(duplicated(d), collapse = ","), "\n")
