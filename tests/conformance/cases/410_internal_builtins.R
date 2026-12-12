internals <- .Internal(builtins(TRUE))
all_builtins <- .Internal(builtins(FALSE))
print("+" %in% all_builtins)
print("builtins" %in% internals)
print("+" %in% internals)
print(length(internals) > 0)
print(length(all_builtins) >= length(internals))
local({
   internals <- .Internal(builtins(TRUE))
   public <- .Internal(builtins(FALSE))
   stopifnot(all(c("eval", "builtins", "bcVersion", "compilePKGS", "sys.calls",
                   "commandArgs", "copyDFattr", "cbind", "getNamespaceValue") %in% internals),
             !any(c("+", "if", "rportCompileExpression", "mkjunction") %in% internals),
             all(c("eval", "mean", "get", "length", "+", "if") %in% public),
             !any(c("bcVersion", "compilePKGS") %in% public),
             identical(.Internal(builtins(NA)), public),
             identical(.Internal(builtins(2L)), internals),
             identical(.Internal(builtins("TRUE")), internals),
             !anyDuplicated(internals), !anyDuplicated(public))
   for (n in c("eval", "options", "cbind", "do.call"))
       stopifnot(inherits(tryCatch(.Primitive(n), error=identity), "error"))
   print(TRUE)
})
local({
    alias <- .Primitive("if")
    stopifnot(identical(typeof(alias), "special"), identical(mode(alias), "function"),
              identical(typeof(.Primitive("+")), "builtin"))
    for (n in c("if", "quote", "log", "rep", "round", "signif", "switch", "[", "&&", "||")) {
        f <- .Primitive(n)
        stopifnot(typeof(f) == "special", typeof(unserialize(serialize(f, NULL))) == "special")
    }
    print(tryCatch(cat(alias), error=conditionMessage))
    print(tryCatch(alias[1L], error=conditionMessage))
    print(tryCatch(is.na(alias), warning=conditionMessage))
})
