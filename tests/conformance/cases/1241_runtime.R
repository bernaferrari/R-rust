# Session-facing base behavior. Host permissions and callback contracts
# are exercised separately by native and browser embedding tests.
probe <- function(n, x) {
    cat(n,"\n",sep="")
    withCallingHandlers(tryCatch(dput(x),error=function(e)cat("error ",conditionMessage(e),"\n",sep="")),warning=function(w){
        cat("warning ",conditionMessage(w),"\n",sep="")
        invokeRestart("muffleWarning")
    })
}
probe("atomic",list(as.list(1:4),as.list(c(a=1,b=NA_real_)),as.list(raw(2))))
probe("temporary",c(nzchar(tempdir()),identical(tempdir(), Sys.getenv("R_SESSION_TMPDIR")),identical(dirname(tempfile()),tempdir())))
probe("interactive",interactive())
probe("locale",nzchar(c(Sys.getlocale("LC_COLLATE"),Sys.getlocale("LC_TIME"),Sys.getlocale("LC_NUMERIC"))))
probe("capabilities",names(capabilities(c("sockets","fifo","libcurl","ICU","invalid"))))
probe("gc",{
    g<-gc()
    # The optional limit column depends on the session's configured caps.
    list(rownames(g),all(g[,1]>0),all(g[,3]>0),length(gc.time()),
         names(memory.profile()),all(memory.profile()[c("char","integer","double","list")]>0))
})
p<-tempfile()
probe("file access",{
    writeLines("data",p)
    z<-list(unname(file.access(c(p,paste0(p,"-absent")),0)),unname(file.access(p,4)),unname(file.access(p,2)))
    unlink(p)
    z
})
probe("type",file.access("foo",8))
probe("session env",{
    Sys.setenv(RPORT_TEST_BOUNDARY="hello")
    a<-Sys.getenv("RPORT_TEST_BOUNDARY")
    Sys.unsetenv("RPORT_TEST_BOUNDARY")
    c(a,Sys.getenv("RPORT_TEST_BOUNDARY",unset="absent"))
})
probe("home",{
    old<-Sys.getenv("HOME")
    Sys.setenv(HOME="/session-home")
    expanded<-path.expand(c("~","~/file","./plain",NA_character_))
    Sys.setenv(HOME=old)
    expanded
})
