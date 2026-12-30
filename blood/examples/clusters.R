# Render with --export branches.png branches.png
library(cluster)
x <- matrix(c(1, 2, 2, 3, 5, 5, 8, 9, 1, 2, 5, 4, 4, 5, 2, 2), ncol = 2)
rownames(x) <- LETTERS[1:8]
hc <- hclust(dist(x), method = "complete")
ag <- agnes(x, method = "complete")
converted <- as.hclust(ag)
stopifnot(isTRUE(all.equal(hc$height, converted$height)),
          identical(hc$labels, converted$labels))
png("branches.png", width = 880, height = 440)
par(mfrow = c(1, 2))
plot(hc, main = "Complete linkage", hang = -1, col = "#176876")
plot(converted, main = "AGNES", col = "#974632")
dev.off()
