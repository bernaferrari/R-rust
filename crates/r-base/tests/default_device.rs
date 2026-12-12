use r_base::session::Session;

#[test]
fn page_creation_validates_default_device_and_recovers() {
    let mut session = Session::new();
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
