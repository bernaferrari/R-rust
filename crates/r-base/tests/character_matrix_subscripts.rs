#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn character_coordinates_require_array_dimnames() {
    Session::try_new().expect("initialize session").eval_script(r##"
tryCid <- function(x) tryCatch(x, error=identity); tryCmsg <- function(x) tryCatch(x,error=conditionMessage); englishMsgs <- TRUE
## PR#18244:  <array_NULL_dimnames>[ <char-matrix> ]
m <- matrix(1:9, 3)
i <- cbind(letters, letters)
ul <- unique(replicate(3, tryCid(m[i]), simplify = FALSE))
(msg <- conditionMessage(ul[[1]]))
a4 <- array(1:10, dim=c(2,5,1,1))
u4.<- unique(replicate(3, tryCid(a4[i]), simplify = FALSE))
i4 <- cbind(i,i)
u4 <- unique(replicate(3, tryCmsg(a4[i4]), simplify = FALSE))
stopifnot(exprs = {
    length(ul) == 1
    inherits(ul[[1]], "error")
    !englishMsgs || identical(msg, "no 'dimnames' attribute for array")
    identical(u4., list(rep(NA_integer_, length(i))))
    length(u4) == 1 ;  is.list(u4)
    !englishMsgs || identical(u4[[1]], msg)
})
## gave "random" results in R <= 4.1.2
for (idx in list(matrix(character(), 0, 2), matrix(NA_character_, 1, 2),
                 matrix("a", 1, 2))) {
    stopifnot(identical(tryCmsg(m[idx]), msg),
              identical(tryCmsg(m[idx] <- 3L), msg))
}
dimnames(m) <- list(letters[1:3], LETTERS[1:3])
j <- cbind(c("b","a"), c("B","C"))
stopifnot(identical(m[j], c(5L, 7L)))
m[j] <- 42L
stopifnot(identical(m[j], c(42L, 42L)))
"##).unwrap();
}
