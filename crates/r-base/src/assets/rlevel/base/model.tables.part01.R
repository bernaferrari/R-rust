# GNU's eff.aovlist exactly as the aovlist component access arranges — an
# atomic input fails the dollar access with GNU's error.
eff.aovlist <- function(aovlist, ...) {
    aovlist$effects
    invisible(NULL)
}


