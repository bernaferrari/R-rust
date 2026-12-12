p <- function(id, expr) {
 cat(id, "\n", sep="")
 withCallingHandlers(tryCatch(force(expr), error=function(e)cat("E ",conditionMessage(e),"\n",sep="")), warning=function(w){cat("W ", conditionMessage(w), "\n",sep=""); invokeRestart("muffleWarning")})
 invisible()
}
sym <- as.name("a b")
p(1, {print(sym);print(sym, backtick=FALSE);dput(deparse(sym,backtick=FALSE)); dput(deparse(sym,backtick=TRUE))})
p(2, as.name(""))
p(3, { print(`+`);dput(deparse(`+`));print(.Primitive("length")) })
p(4, {options(deparse.cutoff=24L);print(quote(abcdef(a=1, abcdefghij=2, abcdefghijk=3, abcdefghijk=4)));options(deparse.cutoff=60L)})
p(5, parse(text="'incomplete"))
p(6, dput(eval(parse(text=paste0('"a', "\\", "\n", 'b"')))))
p(7, { dput(deparse(quote(a %foo% b)));dput(deparse(quote(`%foo%`(a=x,b=y)))) })
p(8, { expr <- parse(text="x <- 2L", keep.source=TRUE);dput(getParseData(expr)$text) })
p(9, parse(text="x + )"))
p(10, parse(text="'\\q'"))
# See 1238 for source directives.
p(12, dput(deparse(list(quote(a),quote(a+b)), control="quoteExpressions")))
for(n in c("x", "a b", "if", 'x"y')) for(b in c(FALSE,TRUE)) {
    p(13, dput(deparse(as.name(n),control="S_compatible",backtick=b)))
}
for(s in c("`a\\tb`","`a\\x41b`","`a\\u0061b`","`a\\q`","`a\\141b`","`a\\\\b`")) p(14,dput(as.character(parse(text=s)[[1]])))
for (width in c(10, 19, 20, 500, 501, NA_integer_)) {
    p(15, dput(deparse(quote(a+b),width.cutoff=width)))
}
p(16, {
    f <- compiler::cmpfun(function(x) x)
    g <- compiler::cmpfun(function(x) x + 1L)
    compiled <- function(f) grep("^<bytecode: 0x[0-9a-f]+>$",capture.output(print(f)),value=TRUE)
    dput(c(length(compiled(f)),length(compiled(g)),length(compiled(function(x) x))))
    dput(identical(compiled(f),compiled(f)))
    dput(identical(compiled(f),compiled(g)))
})
p(17, {x <- structure(quote(f(a)), test="call"); print(x);dput(deparse(x,control="all")); dput(deparse(structure(expression(a),test="expr"),control="all"))})
p(18, {print(as.name("if")); dput(deparse(as.name("if"))); dput(deparse(as.name("if"),backtick=TRUE))})
p(19, {dput(environmentName(as.environment("package:stats")))})
p(20, dput(grepl("<environment: 0x[0-9a-f]+>",capture.output(dput(new.env())))))
p(21, dput(eval(parse(text="1\u00a0+\u00a02"))))
