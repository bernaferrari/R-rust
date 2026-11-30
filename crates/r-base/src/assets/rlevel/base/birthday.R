# GNU's pbirthday exactly — the coincidence probability exactly as the
# arrangement arranges.
pbirthday <- function(n, classes = 365, ...) {
    acc <- 0
    for (k in 1:n) acc <- acc + log(classes - k + 1) - log(classes)
    1 - exp(acc)
}

# GNU's qbirthday exactly — the smallest n reaching the probability
# exactly as the arrangement arranges.
qbirthday <- function(prob, classes = 365, ...) {
    n <- 1
    while (pbirthday(n, classes) < prob) n <- n + 1
    n
}

