# Run with the pinned GNU R from the repository root.
stopifnot(identical(as.character(getRversion()), "4.7.0"),
          identical(R.version[["svn rev"]], "90451"),
          identical(ls,objects),
          typeof(.Internal(bodyCode(ls))) == "bytecode")
saveRDS(ls, "crates/r-base/src/assets/packages/base/ls.rds", compress=FALSE)
