# GNU's asOneSidedFormula exactly — the one-sided coercion exactly as the
# formula lattice arranges.
asOneSidedFormula <- function(object) {
    if (is.character(object)) {
        return(eval(parse(text = paste0("~", object[1]))[[1]]))
    }
    object
}


