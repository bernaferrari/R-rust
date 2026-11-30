# Regenerate with the rport runtime itself — the fixtures are native RBG1
# blobs since the GNU wire format retired: run the same saveRDS calls in an
# rport host session targeting this directory.
arguments <- commandArgs(trailingOnly=TRUE)
directory <- if(length(arguments)) arguments[[1L]] else "."
dir.create(directory,recursive=TRUE,showWarnings=FALSE)
value <- list(x=c(1L,2L,3L),message="café",missing=NA_real_)
saveRDS(value,file.path(directory,"plain.rds"),compress=FALSE)
saveRDS(value,file.path(directory,"gzip.rds"))
stopifnot(identical(readRDS(file.path(directory,"plain.rds")),value),
          identical(readRDS(file.path(directory,"gzip.rds")),value))
cat("GNU_BROWSER_RDS_FIXTURES_PASS\n")
