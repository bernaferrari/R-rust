cat(tryCatch(as.ts(list()), error = function(e) conditionMessage(e)), "\n", sep = "")
cat(tryCatch(plot.ts(list()), error = function(e) conditionMessage(e)), "\n", sep = "")
cat(tryCatch(ts.plot(), error = function(e) conditionMessage(e)), "\n", sep = "")
cat(is.null(ts.plot(1:5)), "\n", sep = "")

# Plot windows, panel ordering, plot.xy conditions and factor ticks
invisible(pdf(NULL))
plot(c(1, 10, 100), c(1, 10, 100), log="xy", xaxs="i", yaxs="i")
print(par("xlog"))
print(par("ylog"))
print(round(par("usr"), 5))
for (kind in c("h","s","S")) {
    plot(1:3, type=kind, panel.first=cat("first\n"), panel.last=cat("last\n"))
    print(round(par("usr"),5))
}
plot(NA, xlim=c(0,1), ylim=c(0,1))
print(round(par("usr"),5))
plot(1:3,asp=1)
print(isTRUE(all.equal(diff(par("usr")[1:2])/par("pin")[1],diff(par("usr")[3:4])/par("pin")[2])))
invisible(dev.off())
invisible(pdf(NULL))
plot(1:3)
for(a in list(factor(c("a","b")),factor(1:3),structure(1:3,class="factor"),structure(c(1L,4L),levels=c("a","b"),class="factor"))) {
 tryCatch(dput(axis(1,at=a)),error=function(e)cat(conditionMessage(e),"\n",sep=""))
}
tryCatch(withCallingHandlers(plot(1:3,type="zz"),warning=function(w){print(conditionMessage(w));print(conditionCall(w));invokeRestart("muffleWarning")}),error=function(e){print(conditionMessage(e));print(conditionCall(e))})
invisible(dev.off())
invisible(pdf(NULL))
plot(1:3)
ticks <- axis(1, at=factor(c("x","y")))
print(typeof(ticks))
for (b in list(ticks, structure(c(1L,3L),class="factor",levels=c("a","b")),factor(c("y",NA,"x")))) {
    tryCatch(dput(as.character(b)),error=function(e)cat(conditionMessage(e),"\n",sep=""))
}
tryCatch(print(ticks),error=function(e)cat(conditionMessage(e),"\n",sep=""))
invisible(dev.off())
