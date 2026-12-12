cat(deparse(update.formula(y ~ x, ~ . + z)), "\n", sep = "")

# GNU R PR 15735 covers a 32-variable formula and nested removals.
myFormula <- as.formula(paste(c("y ~ x0", paste0("x", 1:30)), collapse = "+"))
ans <- update(myFormula, . ~ . - w1)
stopifnot(identical(ans, myFormula))
updateArgument <-
    as.formula(paste(c(". ~ . ", paste0("w", 1:30)), collapse = " - "))
ans2 <- update(myFormula, updateArgument)
stopifnot(identical(ans2, myFormula))

check <- function(old, new) {
  f <- update.formula(old, new)
  stopifnot(identical(environment(f), environment(old)))
  print(deparse(f))
}
check(y ~ a+b, . ~ . - a)
check(y ~ a+b, ~ log(.) + I(x^2))
check(y ~ a, log(.) ~ . + a)
check(y ~ a, ~ offset(.) + I(.^2))
check(y ~ a, ~ f(z=.) + b)
check(~ a, ~ . + b)
check(y ~ x, ~ . + .)
check(y ~ a, ~ f(z=., arg=NULL) + b)
