print(rank(c(3, 1, 1), ties.method = "average"))
print(rank(c(3, 1, 1), ties.method = "first"))
print(rank(c(3, 1, 1), ties.method = "last"))
print(rank(c(3, 1, 1), ties.method = "min"))
print(rank(c(3, 1, 1), ties.method = "max"))
print(rank(c("b", "a", "a"), ties.method = "last"))

# Lists, raw and expression keys can enter order() without a comparison.
# A secondary key is compared only if earlier keys tie.
for (x in list(list(2, 1), raw(2), expression(a, b))) {
    for (n in 0:2) {
        z <- x[seq_len(n)]
        print(tryCatch(order(z), error = conditionMessage))
        print(tryCatch(order(z, seq_along(z)), error = conditionMessage))
        print(tryCatch(order(seq_along(z), z), error = conditionMessage))
        print(tryCatch(rank(z), error = conditionMessage))
        print(tryCatch(rank(z, ties.method = "min"), error = conditionMessage))
    }
}
