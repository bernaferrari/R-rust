# GNU's reorder exactly — the factor arrangement orders levels by the
# aggregate score exactly as the mean-lattice arranges.
# GNU's canonical reorder arrangement exactly — one generic, the dots
# forwarding arguments to every method exactly as they arrived.
reorder <- function(x, ...) UseMethod("reorder")
