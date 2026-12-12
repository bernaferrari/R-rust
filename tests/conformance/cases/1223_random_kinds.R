kinds <- c("Wichmann-Hill", "Marsaglia-Multicarry", "Super-Duper", "Mersenne-Twister",
           "Knuth-TAOCP", "Knuth-TAOCP-2002", "L'Ecuyer-CMRG")
for (kind in kinds) {
    suppressWarnings(set.seed(2106L, kind))
    initial <- .Random.seed
    draws <- runif(1251)
    saved <- .Random.seed
    ids <- sample.int(65537L, 6L)
    after <- .Random.seed
    .Random.seed <- saved
    stopifnot(identical(sample.int(65537L, 6L), ids), identical(after, .Random.seed))
    cat(kind, length(initial), initial[1:3], sprintf("%a", draws[c(1, 100, 101, 625, 1251)]),
        saved[2:3], ids, "\n")
    set.seed(2106L, "Mersenne-Twister")
    suppressWarnings(RNGkind(kind))
    cat(.Random.seed[2:3], sprintf("%a", runif(1)), "\n")
}

for (kind in c("Buggy Kinderman-Ramage", "Ahrens-Dieter", "Box-Muller",
               "Inversion", "Kinderman-Ramage")) {
    set.seed(-71L, "L'Ecuyer-CMRG")
    suppressWarnings(RNGkind(normal.kind = kind))
    draws <- c(rnorm(1), rnorm(6), rlnorm(1), rgamma(1, 3), rt(1, 7), runif(1))
    cat(kind, .Random.seed[1], sprintf("%.12g", draws), .Random.seed[2:7], "\n")
}

for (expr in list(quote(set.seed(1, "Knuth")), quote(RNGkind("user-supplied")),
                  quote(set.seed(1, normal.kind = "Buggy")),
                  quote(RNGkind(normal.kind = "user-supplied")),
                  quote(set.seed(1, normal.kind = "xx")))) {
    tryCatch(eval(expr), error = function(e) cat(conditionMessage(e), "\n"))
}
