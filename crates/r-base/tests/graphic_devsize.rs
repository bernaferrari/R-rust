#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn devsize_tracks_the_active_device_and_recovers_from_startup_errors() {
    let mut s = Session::try_new().expect("initialize session");
    s.eval_script(r#"
events <- 0L
options(device=function(...){gc(); events <<- events+1L; pdf(NULL,width=5.125,height=3.25)})
msg <- tryCatch(.External(grDevices:::C_devsize,{gc();events<<-events+1L;0}), error=conditionMessage)
stopifnot(identical(msg,"Incorrect number of arguments (1), expecting 0 for 'devsize'"),
          events==1L,as.integer(dev.cur())==1L)
stopifnot(identical(.External(grDevices:::C_devsize),c(369,234)),
          isTRUE(all.equal(dev.size(),c(5.125,3.25))),events==2L)
pdf(NULL,width=8,height=4,pointsize=15)
stopifnot(identical(dev.size("px"),c(576,288)),
          isTRUE(all.equal(dev.size("cm"),c(20.32,10.16))))
invisible(dev.off())
stopifnot(identical(dev.size("px"),c(369,234)))
invisible(dev.off())
options(device=function(...){gc();stop("device startup failed")})
stopifnot(identical(tryCatch(dev.size(),error=conditionMessage),"device startup failed"),
          as.integer(dev.cur())==1L)
options(device=function(...)pdf(NULL,width=4,height=4))
stopifnot(isTRUE(all.equal(dev.size(),c(4,4))))
"#).unwrap();
}
