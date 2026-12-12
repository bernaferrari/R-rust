# Coercion preserves singleton bytes, while nested calls use the right print controls.
for (encoding in c("bytes","latin1")) {
 s <- rawToChar(as.raw(c(0xe9,0xff)))
 Encoding(s) <- encoding
 for (x in list(list(s), as.expression(list(s)), pairlist(s))) {
  y <- as.character(x)
  cat(encoding, typeof(x), Encoding(y), as.integer(charToRaw(y)), "\n")
 }
 v <- 1
 attr(v, "names") <- pairlist(list(s))
 cat("attr", Encoding(names(v)), as.integer(charToRaw(names(v))), "\n")
 names(v) <- pairlist(s)
 cat("names", Encoding(names(v)), as.integer(charToRaw(names(v))), "\n")
}
dput(as.character(list(NA_character_, "NA", "\n", "a\\b",list(NA_character_))))
dput(as.character(pairlist(NA_character_, "NA", "\n", "a\\b",list(NA_character_))))
s <- paste0('a"',strrep("x",513),", ",strrep("y",10))
print(identical(as.character(list(list(s))),paste0("list(\"", "a\\\"", strrep("x",513), ", ", strrep("y",10), "\")")))
print(identical(deparse(s), paste0('"a\\"', strrep("x",513),", ",strrep("y",10),'"')))
x<-as.call(list(quote(f),structure(1:3,class="labels"),c(a=1L,b=2L)))
print(x);print(deparse(x));dput(x);print(as.expression(list(x)))
print(as.call(list(quote(f),quote(a),quote(b))))
