# GNU's .format_perc exactly as the percentage-labelling arrangement arranges.
.format_perc <- function(probs, digits)
    paste(format(100 * probs, trim = TRUE, scientific = FALSE, digits = digits), "%")

