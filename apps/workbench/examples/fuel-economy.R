# Fuel economy and vehicle weight
cars <- mtcars
fit <- lm(mpg ~ wt, data = cars)
round(coef(fit), 2)

plot(cars$wt, cars$mpg,
     main = "Heavier cars use more fuel",
     xlab = "Weight (1,000 lb)",
     ylab = "Miles per gallon",
     pch = 19, cex = 1.4,
     col = "#147D73")
abline(fit, col = "#DD5937", lwd = 3)
