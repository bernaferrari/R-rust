# GNU's xor exactly as the logical identity arranges.
xor <- function(x, y) (x | y) & !(x & y)

