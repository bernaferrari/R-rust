## Exercise the workloads behind the optional PCRE JIT guard on Blood's
## portable matcher. These are correctness checks, not native JIT timings.
for (n in c(seq(5000L,10000L,1000L),20000L,50000L,100000L)) {
    x <- strrep("a", n)
    stopifnot(grepl("(a|b)+", x, perl=TRUE))
}
words <- c("GNU", "licenses", "share", "freedom", "your", "users",
           "change", "gnu", "", NA_character_)
for (study in c(FALSE,TRUE)) for (jit in c(FALSE,TRUE)) {
    options(PCRE_study=study, PCRE_use_JIT=jit)
    for (n in c(5L, 50L)) {
        x <- rep(words, n)
        stopifnot(identical(grep("[gu]", x, perl=TRUE),
                            which(rep(c(FALSE,FALSE,FALSE,FALSE,TRUE,TRUE,
                                        TRUE,TRUE,FALSE,FALSE), n))))
    }
    x <- c(rep(strrep("a",1023L),10L), "xxx", "x!", NA_character_)
    stopifnot(identical(grep("([^[:alpha:]]|a|b)+", x, perl=TRUE), c(1:10,12L)))
    x <- rep("a test of capitalizing", 50)
    stopifnot(identical(gsub("(\\w)(\\w*)", "\\U\\1\\L\\2", x, perl=TRUE),
                        rep("A Test Of Capitalizing", 50)))
}
