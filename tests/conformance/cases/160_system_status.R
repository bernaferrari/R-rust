status <- system("false")
status

probe <- function(expr) {
    withCallingHandlers(
        tryCatch(dput(expr), error=function(e)
            cat("error ", conditionMessage(e), "\n", sep="")),
        warning=function(w) {
            cat("warning ", conditionMessage(w), "\n", sep="")
            invokeRestart("muffleWarning")
        })
}
system("echo diagnostic >&2")
probe(system("printf 'a\\n\\nb\\n'; exit 7", intern=TRUE))
probe(system("kill -TERM $$"))
probe(system2("printf", shQuote("a\\n\\nb\\n"), stdout=TRUE))
probe(system2("cat", input=c("A","","B"), stdout=TRUE))
probe(system2("sh", c("-c", shQuote('printf "%s" "$RPORT_A"')),
              env="RPORT_A=7", stdout=TRUE))
probe(system2("sh", c("-c", shQuote("echo bad >&2; exit 3")),
              stdout=TRUE, stderr=TRUE))
probe(system2("rport_no_such_command", stderr=FALSE))
dest <- tempfile(pattern="two words ")
probe(system2("cat", input=c("one", "two"), stdout=dest))
probe(system2("cat", stdin=dest, stdout=TRUE))
unlink(dest)
