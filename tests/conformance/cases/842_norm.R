m <- matrix(c(1, 2, 3, 4), 2, 2)
cat(norm(m, "1"), "\n", sep = "")
cat(norm(m, "I"), "\n", sep = "")
cat(round(norm(m, "F"), 4), "\n", sep = "")
cat(norm(m, "M"), "\n", sep = "")
cat(norm(m, "O"), "\n", sep = "")
m <- matrix(c(1,1,0,1),2)
for (x in list(m, numeric(0), 1:3, c(1,NA), matrix(0,2,3)))
    print(norm(x,"2"))
for (kind in c("1","I","F","O","M")) print(norm(m,kind))
print(c(kappa(m, norm="1"), kappa(m, norm="I")))
print(c(kappa(m, norm="1", exact=TRUE), kappa(m, norm="I", exact=TRUE, inv_z=diag(2))))
print(c(kappa(m, method="direct", norm="1"), kappa(m, method="direct", triangular=TRUE, uplo="L")))
print(c(kappa(m, method="direct", triangular=TRUE, uplo="L", LINPACK=FALSE)))
z <- matrix(c(1+1i,0,0,2+2i),2)
for (f in list(det, determinant))
    cat(tryCatch(f(z), error = function(e) conditionMessage(e)), "\n", sep = "")
for (a in list(matrix(c(0,1i,-1i,0),2), matrix(c(1i,0,3,2+2i),2))) {
    ev <- eigen(a, symmetric = FALSE)
    vals <- eigen(a, symmetric = FALSE, only.values = TRUE)
    cat(typeof(ev$values), typeof(ev$vectors), is.null(vals$vectors),
        max(abs(vals$values - ev$values)) < 1e-10, "\n", sep = "|")
    cat(paste(round(ev$values, 8), collapse = ","), "\n", sep = "")
    for (j in 1:2) {
        v <- ev$vectors[,j]
        cat(max(abs((a %*% v)[,1] - ev$values[j]*v)) < 1e-10, "\n", sep = "")
    }
}
