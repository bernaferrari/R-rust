# Render with --export density.png density.png
set.seed(42)
x <- rnorm(1800)
y <- 0.75*x + rnorm(length(x), sd = 0.6)
palette <- colorRampPalette(c("#ffffff","#badbdc","#418b96","#10375c"), space="Lab")
png("density.png", width=680, height=480)
smoothScatter(x, y, nbin=96, colramp=palette, nrpoints=35,
              main="Density of correlated samples", xlab="X", ylab="Y")
dev.off()
