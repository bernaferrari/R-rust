#!/bin/sh
# Measure the remaining distance between rport's baseenv primitive surface
# and GNU's exact oracle: tools::langElts plus the .ArgsEnv and
# .GenericArgsEnv prototype names.  This file deliberately lives beside the
# fragments rather than in the manifest; it is accounting infrastructure,
# not bootstrap source.
set -eu
ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/../../../../../../" && pwd)
TMP=$(mktemp "${TMPDIR:-/tmp}/rport-burn-down.XXXXXX.R")
trap 'rm -f "$TMP"' EXIT HUP INT TERM
cat > "$TMP" <<'RSCRIPT'
base_names <- ls(baseenv(), all.names=TRUE)
primitive_flags <- vapply(base_names,
    function(n) is.primitive(get(n, envir=baseenv())), logical(1L))
prims <- base_names[primitive_flags]
cat("BURNDOWN baseenv-primitives ", length(prims), "\n", sep="")
langElts <- c("(", "{", ":", "~",
              "<-", "<<-", "=",
              "[", "[[", "[[<-", "[<-", "@", "@<-", "$", "$<-",
              "&&", "||",
              "break", "for", "function", "if", "next", "repeat", "return", "while")
if (any(base_names == ".ArgsEnv") && any(base_names == ".GenericArgsEnv")) {
    known <- unique(c(ls(.GenericArgsEnv, all.names=TRUE),
                      ls(.ArgsEnv, all.names=TRUE),
                      langElts))
    extra <- setdiff(prims, known)
    missing <- setdiff(known, prims)
    cat("BURNDOWN gnu-oracle-union ", length(known), "\n", sep="")
    cat("BURNDOWN extra-primitives ", length(extra), "\n", sep="")
    cat("BURNDOWN missing-oracle-primitives ", length(missing), "\n", sep="")
    cat("BURNDOWN extra-first ", paste(head(sort(extra), 40), collapse=" "), "\n", sep="")
    cat("BURNDOWN missing-first ", paste(head(sort(missing), 40), collapse=" "), "\n", sep="")
} else {
    cat("BURNDOWN gnu-oracle-union unavailable\n")
}
RSCRIPT
printf 'source("%s")\n' "$TMP" | "$ROOT/target/debug/r-host-cli" 2>&1 |
    grep 'BURNDOWN' | sed -E 's/^\[[0-9]+\]> //'
