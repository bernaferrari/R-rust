library(nnet)
fit <- multinom(Species ~ Petal.Length + Petal.Width, data=iris, decay=.01, trace=FALSE)
print(fit$convergence)
print(fit$deviance)
hold <- iris[c(1,51,101),]
print(predict(fit, hold))
print(round(predict(fit, hold, type="probs"),6))
stopifnot(fit$convergence == 0, abs(fit$deviance-50.3674409)<1e-6,
          identical(as.character(predict(fit, hold)),as.character(hold$Species)))
stopifnot(identical(as.character(packageVersion("nnet")), "7.3.21"))
cat(sprintf("%.8f", fit$fitted.values), sep = "\n")
