# Identical work in each fresh process. Read clocks only outside the
# operation. Linux exposes thread CPU nanoseconds in schedstat field 1.
thread_cpu <- function() {
    path <- "/proc/thread-self/schedstat"
    if (!file.exists(path)) return(NA_real_)
    tryCatch({
        fields <- strsplit(readLines(path, n = 1L), " ", fixed = TRUE)
        as.numeric(fields[[1L]][1L]) * 1e-9
    }, error = function(e) NA_real_)
}
cat("Rprof", as.integer(capabilities("Rprof")), "\n")
measure <- function(kind, entry) {
    thread <- thread_cpu()
    start <- as.numeric(Sys.time())
    before <- proc.time()
    value <- entry()
    delta <- as.numeric(proc.time() - before)
    end <- as.numeric(Sys.time())
    thread <- thread_cpu() - thread
    cat(kind, sprintf("%.6f", start), sprintf("%.6f", end), sum(delta[1:2]),
        thread, delta[3], sum(delta[4:5]), sprintf("%.12g", value), "\n")
    value
}
m <- matrix(sin(seq_len(640L * 640L)), 640L)
control <- measure("control", function() 0)
# Use an identical blocking child on both engines, including hosts whose
# R implementation does not provide Sys.sleep.
status <- measure("blocking", function() system2("/bin/sleep", "0.12"))
answer <- measure("matmul", function() (m %*% m)[1L, 1L])
stopifnot(status == 0, isTRUE(all.equal(answer, sum(m[1L, ] * m[, 1L]))))
