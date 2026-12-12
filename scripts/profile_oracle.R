# Run with the pinned GNU Rscript --vanilla. Counts are observations, not
# goldens. ITIMER_PROF measures process CPU on Unix, not a thread clock.
# Forked workers run their own matrix products. Start them before sampling
# so they cannot inherit an active profiler or its output connection.
stopifnot(.Platform$OS.type == "unix", capabilities("Rprof"))
interval <- if (identical(Sys.info()[["sysname"]], "Linux")) 0.01 else 0.001
m <- matrix(sin(seq_len(640L * 640L)), 640L)
empty <- function() NULL
blocking <- function() Sys.sleep(0.12)
matmul <- function() (m %*% m)[1L, 1L]
worker <- function() {
    start <- proc.time()
    answer <- matmul()
    list(answer = answer, cpu = sum((proc.time() - start)[1:2]))
}
collect <- function() parallel::mccollect(workers)
report <- function(event, label, entry, iteration) {
    filename <- tempfile("profile-")
    on.exit(unlink(filename))
    start <- proc.time()
    Rprof(filename, interval = interval, event = event)
    result <- tryCatch(entry(), finally = Rprof(NULL))
    dt <- proc.time() - start
    frames <- readLines(filename)[-1L]
    count <- function(x) sum(grepl(paste0('"', x, '"'), frames, fixed = TRUE))
    child <- if (label == "collect") {
        stopifnot(length(result) == 2L,
                  all(vapply(result, function(x) identical(x$answer, reference), TRUE)))
        sum(vapply(result, function(x) x$cpu, 0.0))
    } else 0
    cat(event, label, iteration, length(frames), count("entry"),
        count("Sys.sleep"), count("%*%"), count("parallel::mccollect"),
        count("worker"), sum(dt[1:2]), dt[[3]], child, "\n")
}
reference <- matmul()
cat("event kind iteration samples entry sleep product collect worker self_cpu elapsed worker_cpu\n")
for (iteration in 1:3) for (event in c("cpu", "elapsed")) {
    report(event, "control", empty, iteration)
    report(event, "blocking", blocking, iteration)
    report(event, "matmul", matmul, iteration)
    if (requireNamespace("parallel", quietly = TRUE)) {
        workers <- list(parallel::mcparallel(worker()), parallel::mcparallel(worker()))
        report(event, "collect", collect, iteration)
    }
}
