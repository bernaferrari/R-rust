use r_base::session::Session;

#[test]
fn page_creation_validates_default_device_and_recovers() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r#"
        graphics.off()
        op <- options(device=function(...) {})
        failure <- 'no active device and default getOption("device") is invalid'
        stopifnot(identical(tryCatch(plot.new(), error=conditionMessage), failure))
        stopifnot(identical(tryCatch(grid::grid.newpage(), error=conditionMessage), failure))
        options(device=function(...) stop("broken"))
        stopifnot(identical(tryCatch(plot.new(), error=conditionMessage), "broken"))
        options(device=function(...) plot.new())
        stopifnot(identical(tryCatch(plot.new(), error=conditionMessage), failure))
        called <- 0L
        localDevice <- function() { called <<- called + 1L; pdf(NULL) }
        options(device="localDevice")
        plot.new()
        grid::grid.newpage()
        stopifnot(called == 1L, dev.cur() == 2L)
        graphics.off()
        options(device=localDevice)
        grid::grid.newpage()
        stopifnot(called == 2L, dev.cur() == 2L)
        graphics.off()
        options(op)
    "#,
        )
        .unwrap();
}

#[test]
fn portable_default_opens_without_writing_files_and_retains_layout() {
    let mut session = Session::try_new().expect("initialize session");
    r_core::vfile::enable_browser_files(&mut session.heap);
    session
        .eval_script(
            r#"
        stopifnot(is.function(getOption("device")), dev.cur()==1L)
        par(mfrow=c(2L,1L))
        plot(1:3)
        stopifnot(dev.cur()==2L, identical(dev.cur(), dev.list()), identical(par("mfrow"),c(2L,1L)))
        dev.new(width=5,height=6)
        stopifnot(dev.cur()==3L,all(par("din")==c(5,6)))
        invisible(dev.off())
        stopifnot(dev.cur()==2L)
        graphics.off()
        stopifnot(dev.cur()==1L, is.null(dev.list()), !file.exists("Rplots.pdf"))
    "#,
        )
        .unwrap();
}
