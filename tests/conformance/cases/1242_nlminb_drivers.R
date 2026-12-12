# All six PORT drivers. Keep callback inputs to check that later iterations
# do not overwrite parameters already passed to R.
fit <- function(bounds, derivatives) {
    seen <- list()
    target <- c(1, 2)
    fn <- function(p) {
        seen[[length(seen) + 1L]] <<- p
        sum((p - target)^2)
    }
    gr <- function(p) 2 * (p - target)
    hs <- function(p) diag(c(2, 2))
    ans <- nlminb(c(first = 5, second = 7), fn,
                  if (derivatives >= 1) gr, if (derivatives == 2) hs,
                  lower = if (bounds) c(2, -5) else -Inf)
    dput(round(ans$par, 7))
    dput(round(ans$objective, 12))
    dput(ans[c("convergence", "iterations", "evaluations", "message")])
    dput(list(first = seen[[1]], calls = length(seen)))
}
for (bounds in c(FALSE, TRUE)) for (d in 0:2) fit(bounds, d)

fn <- function(p) sum(p^2)
gr <- function(p) 2*p
for (bad in list(function(p) 1, function(p) c(NA_real_, 0))) {
    dput(tryCatch(nlminb(c(3, 4), fn, bad), error = conditionMessage))
}
for (bad in list(function(p) diag(3), function(p) diag(c(1, NA_real_)))) {
    dput(tryCatch(nlminb(c(3, 4), fn, gr, bad), error = conditionMessage))
}
dput(nlminb(c(-4, 6), function(x) sum((x - c(3, 2))^2),
            function(x) 2 * (x - c(3, 2)), control = list(iter.max = 1)))
