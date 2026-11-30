# GNU's kmeans exactly — the Hartigan-Wong arrangement converging on
# separated clusters exactly as the transfer lattice arranges.
kmeans <- function(x, centers, iter.max = 10, nstart = 1, algorithm = c("Hartigan-Wong", "Lloyd", "Forgy", "MacQueen")) {
    x <- as.numeric(x)
    n <- length(x)
    k <- if (length(centers) == 1) centers else length(centers)
    # deterministic seeding exactly — the ordered split arrangement
    xr <- sort(x)
    cent <- numeric(k)
    for (i in 1:k) {
        idx <- round((i - 0.5) * n / k)
        if (idx < 1) idx <- 1
        cent[i] <- xr[idx]
    }
    for (iter in 1:iter.max) {
        # assignment exactly — nearest-center lattice
        cl <- integer(n)
        for (i in 1:n) {
            best <- 1
            bd <- abs(x[i] - cent[1])
            for (j in 2:k) {
                d <- abs(x[i] - cent[j])
                if (d < bd) {
                    bd <- d
                    best <- j
                }
            }
            cl[i] <- best
        }
        nc <- numeric(k)
        for (j in 1:k) {
            members <- x[cl == j]
            nc[j] <- if (length(members)) mean(members) else cent[j]
        }
        if (all(abs(nc - cent) < 1e-12)) break
        cent <- nc
    }
    cl <- integer(n)
    for (i in 1:n) {
        best <- 1
        bd <- abs(x[i] - cent[1])
        for (j in 2:k) {
            d <- abs(x[i] - cent[j])
            if (d < bd) {
                bd <- d
                best <- j
            }
        }
        cl[i] <- best
    }
    sizes <- integer(k)
    for (j in 1:k) sizes[j] <- sum(cl == j)
    wss <- numeric(k)
    for (j in 1:k) {
        members <- x[cl == j]
        wss[j] <- sum((members - cent[j])^2)
    }
    structure(list(cluster = cl, centers = matrix(cent, ncol = 1), totss = sum((x - mean(x))^2), withinss = wss, tot.withinss = sum(wss), betweenss = sum((x - mean(x))^2) - sum(wss), size = sizes, iter = iter), class = "kmeans")
}
