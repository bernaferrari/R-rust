# Render with --export heatmap.png heatmap.png
sales <- matrix(c( 8,  3,  7,  2,  5,  9,
                   9,  4,  6,  1,  4,  8,
                   3,  8,  4,  7,  5,  2,
                   1,  9,  2,  8,  6,  3),
                nrow = 6, dimnames = list(LETTERS[1:6], c("Q1", "Q2", "Q3", "Q4")))
png("heatmap.png", width = 640, height = 460)
fit <- heatmap(sales, scale = "none", keep.dendro = TRUE,
               col = c("#f7fbff", "#c6dbef", "#6baed6", "#2171b5", "#08306b"),
               main = "Quarterly sales by region")
dev.off()
stopifnot(identical(sort(fit$rowInd), 1:6), identical(sort(fit$colInd), 1:4),
          inherits(fit$Rowv, "dendrogram"), inherits(fit$Colv, "dendrogram"))
