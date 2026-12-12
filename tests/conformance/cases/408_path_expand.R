print(path.expand("abc"))
print(startsWith(path.expand("~/abc"), path.expand("~")))
print(endsWith(path.expand("~/abc"), "/abc"))
print(length(path.expand(c("~", "~/abc", "abc"))))

# Root paths, missing strings and repeated separators retain their GNU shape.
p <- c(NA_character_, "", "/", "//", "///", "//a", "a//b", "a///b///", "a//b//c", "a/", "a")
print(basename(p))
dput(dirname(p))
print(file.exists(NA_character_))
print(dir.exists(NA_character_))
print(file.exists(c(NA_character_,""),"."))
print(dir.exists(c(NA_character_,"",".")))
for (op in list(file.exists, dir.exists, basename, dirname, path.expand, normalizePath)) {
    print(tryCatch(op(NA), error=conditionMessage))
}
stopifnot(identical(path.expand(NA_character_), NA_character_),
          identical(dirname("~/leaf"), path.expand("~")),
          identical(basename("~"), basename(path.expand("~"))),
          identical(path.expand("~rport_nomatch_1/x"), "~rport_nomatch_1/x"),
          identical(normalizePath("~/rport-missing-leaf", mustWork=FALSE),
                    path.expand("~/rport-missing-leaf")))
