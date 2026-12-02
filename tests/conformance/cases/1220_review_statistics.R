y <- c(1, 2, 100)
describe_fit <- function(fit) {
    cat(sprintf("%.8f", unname(coef(fit))), "\n")
    cat(paste(sprintf("%.8f", fitted(fit)), collapse = ","), "\n")
    cat(paste(sprintf("%.8f", residuals(fit)), collapse = ","), "\n")
    cat(fit$df.residual, paste(names(fit$residuals), collapse = ","), "\n")
}
describe_fit(lm(y ~ 1, weights = c(1, 1, 0)))
describe_fit(lm(y ~ 1, subset = 1:2))
describe_fit(lm(y ~ 1, offset = c(0, 0, 99)))
d <- data.frame(y = c(2, NA_real_, 6, 100), keep = c(TRUE, TRUE, TRUE, FALSE),
                w = c(1, 1, 2, NA_real_), o = c(0, 0, 2, NA_real_),
                row.names = c("r1", "r2", "r3", "r4"))
fit <- lm(y ~ 1, d, subset = keep, weights = w, offset = o, na.action = na.exclude)
cat(as.character(fit$na.action), names(fit$na.action), class(fit$na.action), "\n")
describe_fit(fit)
cat(paste(weights(fit), collapse = ","), "\n")
cat(sprintf("%.8f", summary(fit)$sigma), "\n")
bad_weights <- tryCatch({
    lm(y ~ 1, weights = c(1, -1, 1))
    FALSE
}, error = function(e) TRUE)
cat(bad_weights, "\n")

g <- glm(y ~ 1, weights = c(1, 2, 20), subset = 1:2, offset = c(0, 1, 0))
cat(sprintf("%.8f", unname(coef(g))),
    paste(sprintf("%.8f", fitted(g)), collapse = ","), "\n")

counts <- data.frame(success = c(1, 2, 3), failure = c(3, 2, 3), x = 1:3)
g <- glm(cbind(success, failure) ~ x, counts, family = binomial, subset = 1:2)
cat(paste(sprintf("%.8f", coef(g)), collapse = ","), "\n", sep = "")

cat(mean(c(1, 2, 3, 100), trim = .25),
    mean(c(1, NA, 4, 100), .5, TRUE),
    is.nan(mean(numeric())), is.nan(mean(c(1, NaN))), "\n")
warned <- FALSE
ignored <- withCallingHandlers(mean("x"), warning = function(w) {
    warned <<- TRUE
    invokeRestart("muffleWarning")
})
cat(warned, is.na(ignored), "\n")
cat(tryCatch({
    mean(c(1 + 2i, 2 + 3i), trim = .1)
    FALSE
}, error = function(e) TRUE), "\n")

for (type in 1:9) {
    qs <- quantile(c(-Inf, 2:8, Inf), c(0, .31, .50, .875, 1, NA),
                   type = type, names = FALSE)
    cat(paste(sprintf("%.8f", qs), collapse = ","), "\n")
}
cat(names(quantile(1:9, c(0.31, NA), type = 1)), "\n")
cat(tryCatch({
    quantile(c(1, NA_real_))
    FALSE
}, error = function(e) TRUE), "\n")

dates <- as.Date(c("2023-02-29", "2024-02-29", "2024-04-31"), format = "%Y-%m-%d")
cat(paste(as.character(dates), collapse = ","), paste(is.na(dates), collapse = ","), "\n")
cat(as.character(as.Date("29/02/2024", format = "%d/%m/%Y")), "\n")
scaled <- scale(c(a = 1, b = 4, c = 9))
cat(paste(dim(scaled), collapse = ","), paste(rownames(scaled), collapse = ","), "\n")
cat(sprintf("%.8f", attr(scaled, "scaled:center")),
    sprintf("%.8f", attr(scaled, "scaled:scale")), "\n")
scaled <- scale(c(1, NA, 9), center = 1, scale = 2)
cat(paste(as.vector(scaled), collapse = ","), attr(scaled, "scaled:center"),
    attr(scaled, "scaled:scale"), "\n")
