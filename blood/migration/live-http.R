# Opt-in integration test. See migration/live-http.sh for the input URLs.
site <- "https://developer.r-project.org/inet-tests/"
dataURL <- paste0(site, "ch11b.dat")
absent <- paste0(site, "not-found")
stopifnot(attr(curlGetHeaders(dataURL), "status") == 200L,
          attr(curlGetHeaders(absent), "status") == 404L)
dest <- tempfile()
stopifnot(download.file(dataURL, dest, quiet = TRUE) == 0L,
          length(readLines(dest)) == 100L,
          identical(readLines(dataURL), readLines(dest)))
before <- readLines(dest)
failed <- tryCatch(download.file(absent, dest, quiet = TRUE), error = function(e) TRUE)
stopifnot(isTRUE(failed), identical(before, readLines(dest)))
# A sibling resource on the same host must remain unavailable.
stopifnot(inherits(try(readLines(site), silent = TRUE), "try-error"))
