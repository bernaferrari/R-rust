suppressPackageStartupMessages(library(tinyplot))
stopifnot(as.character(packageVersion("tinyplot")) == "0.8.1")
trial <- data.frame(pot = rep(1:3, 2), yield = c(3, 5, 4, 6, 9, 8),
                    cohort = rep(c("Control", "Treatment"), each = 3))
pdf("facets.pdf", width = 7, height = 4)
tinyplot(trial$pot, trial$yield, facet = trial$cohort, pch = 19, col = "#004488",
         xlab = "Pot", ylab = "Yield")
invisible(dev.off())
cat("Exported two field trial facets\n")
