# PCRE releases point to opposite sides of the offending byte. Require
# the complete diagnostic, including the cursor, for either known family.
# The portable engine follows the same family as the macOS reference.
cursorPatterns <- c("(*LIMIT_MATCH=4294967296)a", "(*LIMIT_MATCH=4294967295)a",
                    "a(*FAIL)?b", "(*PRUNE)+", "(*SKIP)*", "(*THEN){1,3}")
cursorAfter <- c("6)a", "5)a", "b", "", "", "")
cursorBefore <- c(")a", ")a", "?b", "+", "*", "}")
cursorFamily <- NULL
reportWarning <- function(p, text) {
    i <- match(p, cursorPatterns)
    if (is.na(i)) {
        cat("warning ", text, "\n", sep="")
        return(invisible(NULL))
    }
    reason <- if (i <= 2L) "(*VERB) not recognized or malformed" else
        "quantifier does not follow a repeatable item"
    prefix <- paste0("PCRE pattern compilation error\n\t'", reason, "'\n\tat '")
    if (is.null(cursorFamily)) {
        cursorFamily <<- if (identical(text, paste0(prefix, cursorAfter[i], "'")))
            cursorAfter else cursorBefore
    }
    stopifnot(identical(text, paste0(prefix, cursorFamily[i], "'")))
    cat("warning PCRE pattern compilation error\n\t'", reason,
        "'\n\tcursor checked\n", sep="")
}
observe <- function(p, expr) {
    cat(p, "\n",sep="")
    withCallingHandlers(tryCatch(dput(expr), error=function(e) {
        cat("error ",conditionMessage(e),"\n",sep="")
    }),warning=function(w) {
        reportWarning(p, conditionMessage(w))
        invokeRestart("muffleWarning")
    })
}
matchOne <- function(p,x) observe(p,{
    m <- regexpr(p,x,perl=TRUE)
    list(as.integer(m),attr(m,"match.length"),attr(m,"capture.start"),attr(m,"capture.length"))
})
for(p in c("(*pla:a)a","(*nla:b)a","(*plb:a)b","(*nlb:x)b","(*positive_lookahead:a)a","(*negative_lookahead:b)a","(*positive_lookbehind:a)b","(*negative_lookbehind:x)b","(?=a)?b","(?=a)+a","(*pla:a)*b","(?<=a){1,2}b","(?=(a))?a","(?!(b))?b")) matchOne(p,"ab")
for(p in c("a(*FAIL)b|ab","a(*F:x)b|a","a(*PRUNE)c|ab","a(*THEN)c|ab","a(*COMMIT)c|ab","a(*SKIP)c|ab","a(*SKIP)(*FAIL)|.","(a(*ACCEPT)b)c","a(*ACCEPT)?z","a(*ACCEPT)??b","a(*ACCEPT){0}b","a(*ACCEPT)+c","(?:a(*THEN)b|ac)d|ab","(a|b)(*PRUNE)b","(a(*PRUNE)c|ab)","(?=a(*ACCEPT)b)a","(?!a(*ACCEPT)b)a","(a)?(?(1)b(*ACCEPT)|x)c","(*COMMIT)ab","(*NO_START_OPT)(*COMMIT)ab","a(*MARK:X)b(*SKIP:X)(*F)|.","(?>a(*MARK:X)b)(*SKIP:X)(*F)|.","(*:X)a(*SKIP:X)(*F)|.")) matchOne(p,"ab")
for(p in c("(*COMMIT)abc","(*NO_START_OPT)(*COMMIT)abc","(*COMMIT)a.c","a+(*PRUNE)b|aa","(a+(*THEN)z|aa)b")) matchOne(p,"xyaacaabc")
observe("skip-sub",gsub("ab(*SKIP)(*F)|.","_","ababxxab",perl=TRUE))
observe("accept-sub",sub("(a(*ACCEPT)b)c","<\\1>","abc",perl=TRUE))
for(p in c("(*MARK)","(*MARK:)","(*:)","(*NO_SUCH_VERB)","(*bad:x)","(*LIMIT_MATCH=)a","(*LIMIT_MATCH=-1)a","(*LIMIT_MATCH=4294967296)a","a(*LIMIT_DEPTH=10)b","(*LIMIT_HEAP=oops)a","(*ACCEPT:foo","a(*FAIL)?b","(*PRUNE)+","(*SKIP)*","(*THEN){1,3}")) observe(p,grepl(p,"ab",perl=TRUE))
# Backtracking state is scoped to the active alternative or assertion.
for(p in c("(?:x|a(*THEN)z)|ab","(?=a(*PRUNE)z)|ab","(?(?=a)a(*ACCEPT)|b)c",
           "(?=(a(*ACCEPT)b))ab","a(*ACCEPT){0,2}?b","(?=(a)){0}a")) matchOne(p,"ab")
# Limit errors are per subject. Start optimization can rule out a
# candidate without spending match frames. Heap admission happens first.
for(p in c("(*LIMIT_MATCH=1)a","(*LIMIT_DEPTH=3)(a)+","(*LIMIT_RECURSION=3)(a)+",
           "(*LIMIT_HEAP=0)a","(*LIMIT_MATCH=0)(*LIMIT_MATCH=2)a",
           "(*LIMIT_MATCH=20)(a+)+$","(*LIMIT_MATCH=4294967295)a"))
    observe(p,grepl(p,c("a","bbb","aaaaaa!"),perl=TRUE))
x <- c("xx","ab","aa",NA_character_)
p <- "(*LIMIT_MATCH=1)a"
observe("sub-limit",sub(p,"!",x,perl=TRUE))
observe("gsub-bytes-limit",gsub(p,"!",x,perl=TRUE,useBytes=TRUE))
observe("gregexpr-limit",lapply(gregexpr(p,x,perl=TRUE),as.integer))
observe("strsplit-limit",strsplit(x,p,perl=TRUE))
