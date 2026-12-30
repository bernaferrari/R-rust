# Run with --export graphs.png graphs.png --export graphs.pdf graphs.pdf
# and --export graphs.svg graphs.svg to keep all three output files.
chart <- function() {
    quarter <- 1:10
    plot(quarter, quarter^2, type = "b", col = "#16679F", pch = 19,
         main = "Quadratic and linear growth", xlab = "Quarter",
         ylab = "Value", lwd = 3)
    lines(quarter, 3 * quarter, col = "tomato", lwd = 2)
    legend("topleft", c("Quadratic", "Linear"), col = c("#16679F", "tomato"),
           lwd = c(3, 2))
}
png("graphs.png", width = 720, height = 450)
chart()
dev.off()
pdf("graphs.pdf", width = 10, height = 6.25)
chart()
dev.off()
svg("graphs.svg", width = 10, height = 6.25)
chart()
dev.off()
