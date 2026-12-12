r <- serialize(list(a = 1:2, b = "x"), NULL, ascii = TRUE)
cat(length(r) > 0, "\n", sep = "")
cat(any(as.integer(r) < 9 | as.integer(r) > 126), "\n", sep = "")
cat(identical(unserialize(r), list(a = 1:2, b = "x")), "\n", sep = "")

# Pinned GNU R 4.7.0 serialize(..., NULL, ascii=TRUE, version=3).
decode <- function(text) unserialize(charToRaw(text))
stopifnot(identical(decode("A\n3\n263936\n197888\n5\nUTF-8\n238\n2\n1\n262153\n15\ndeferred_string\n2\n1\n262153\n4\nbase\n2\n13\n1\n16\n254\n2\n238\n2\n1\n262153\n15\ncompact_realseq\n2\n767\n2\n13\n1\n14\n254\n14\n3\n3\n3\n-1\n254\n13\n1\n0\n254\n"),
                    c("3","2","1")))
stopifnot(identical(decode("A\n3\n263936\n197888\n5\nUTF-8\n238\n2\n1\n262153\n15\ndeferred_string\n2\n1\n262153\n4\nbase\n2\n13\n1\n16\n254\n2\n14\n3\n3.5\n1e-05\n1000000\n525\n1\n8\n1026\n1\n262153\n6\nOutDec\n16\n1\n262153\n1\n,\n254\n254\n"),
                    c("3,5","0,00001","1000000")))
stopifnot(identical(decode("A\n3\n263936\n197888\n5\nUTF-8\n238\n2\n1\n262153\n15\ndeferred_string\n2\n1\n262153\n4\nbase\n2\n13\n1\n16\n254\n2\n14\n6\n1.5\nNA\nNaN\nInf\n-Inf\n3.141592653589793\n13\n1\n0\n254\n"),
                    c("1.5",NA_character_,"NaN","Inf","-Inf","3.14159265358979")))
stopifnot(identical(decode("A\n3\n263936\n197888\n5\nUTF-8\n238\n2\n1\n262153\n12\nwrap_integer\n2\n1\n262153\n4\nbase\n2\n13\n1\n13\n254\n2\n13\n3\n2\n1\nNA\n13\n2\n-1\n0\n254\n"),
                    c(2L,1L,NA_integer_)))
stopifnot(identical(decode("A\n3\n263936\n197888\n5\nUTF-8\n238\n2\n1\n262153\n12\nwrap_integer\n2\n1\n262153\n4\nbase\n2\n13\n1\n13\n254\n2\n13\n6\n1\n2\n3\n4\n5\n6\n13\n2\n1\n1\n254\n"),
                    1:6))
stopifnot(identical(decode("A\n3\n263936\n197888\n5\nUTF-8\n238\n2\n1\n262153\n9\nwrap_real\n2\n1\n262153\n4\nbase\n2\n13\n1\n14\n254\n2\n14\n3\n2\n3.5\n7.25\n13\n2\n1\n1\n254\n"),
                    c(2,3.5,7.25)))
