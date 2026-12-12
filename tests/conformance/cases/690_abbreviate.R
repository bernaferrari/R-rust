cat(abbreviate(c("foo bar")), "\n", sep = "")
cat(paste(abbreviate(c("foo bar", "foo baz")), collapse = ","), "\n", sep = "")
cat(abbreviate(c("Statistics"), minlength = 4), "\n", sep = "")
cat(paste(abbreviate(c("Alabama", "Alaska", "Arizona"), minlength = 4), collapse = ","), "\n", sep = "")
cat(paste(names(abbreviate(c("foo bar"))), collapse = ","), "\n", sep = "")
cat(abbreviate(c("a b c d e f"), minlength = 4), "\n", sep = "")

# Trim before deduplication so inputs differing only in edge spaces
# cannot keep the collision loop alive (GNU PR#4564).
dput(abbreviate(c("A", " A", "A ", " A ")))
words <- c(" Foo bar ", "Foo bar", "Foo baz", "foo biz", "Statistics", "")
for (strategy in c("left.kept", "both.sides"))
    for (strict in c(TRUE, FALSE))
        for (classes in c(TRUE, FALSE))
            dput(abbreviate(words, 4, use.classes = classes, method = strategy,
                            strict = strict, named = FALSE, dot = TRUE))
dput(abbreviate(c(" a", "b"), 0, named = FALSE))
dput(abbreviate(c(NA_character_, "Foo bar", "Foo bar")))
