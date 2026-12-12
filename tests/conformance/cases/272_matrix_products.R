x <- matrix(1:6, 2, 3)
y <- matrix(1:6, 3, 2)
print(x %*% y)
print(crossprod(x))
print(tcrossprod(x))

m <- matrix(c(1, 3, 2, 3, 2, 1), 2, 3)
print(max.col(m, ties.method = "first"))
print(max.col(m, ties.method = "last"))

# PR#9542. A zero scale still gives random ties. Check the selected
# columns and the exact number of draws, including a replayed seed.
set.seed(9542)
saved <- .Random.seed
z <- matrix(0, 10, 10)
w <- max.col(z)
print(w)
after <- .Random.seed
.Random.seed <- saved
stopifnot(identical(w, max.col(z, "r")), identical(after, .Random.seed))
.Random.seed <- saved
invisible(runif(90))
stopifnot(identical(after, .Random.seed))

# Missing rows draw nothing. An earlier tie still draws when superseded.
# Only finite magnitudes set the tolerance; tied infinities still draw.
m <- rbind(c(1,1,NA), c(2,2,NaN), c(1,1,2), c(Inf,1,Inf),
           c(-Inf,-Inf,-Inf), c(-1e6,1,4), c(1,1.000009,1.000018))
set.seed(1)
saved <- .Random.seed
print(max.col(ties.method = "f", m = m))
print(max.col(m, "last"))
print(max.col(matrix(, 2, 0)))
print(max.col(matrix(c("1","3","2","2"), 2)))
stopifnot(identical(saved, .Random.seed),
          identical(max.col(matrix(, 0, 2)), integer()))
print(max.col(m))
print(.Random.seed[2])
