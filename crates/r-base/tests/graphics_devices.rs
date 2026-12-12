use r_base::session::Session;

#[test]
fn event_environment_rechecks_the_requested_device_after_lazy_arguments() {
    let mut session = Session::new();
    session
        .eval_script(
            r#"
        err <- function(expr) tryCatch(expr, error = conditionMessage)
        invalid <- "invalid graphical device number"
        unsupported <- "this graphics device does not support event handling"
        stopifnot(identical(err(getGraphicsEventEnv()), invalid),
                  identical(err(getGraphicsEventEnv(NA_integer_)), invalid),
                  identical(err(getGraphicsEventEnv(65)), invalid))
        pdf(NULL)
        a <- dev.cur()
        caps <- dev.capabilities()
        stopifnot(identical(caps$events, character()), !caps$capture, !caps$locator,
                  identical(caps$rasterImage, "no"))
        pdf(NULL)
        b <- dev.cur()
        stopifnot(is.null(getGraphicsEventEnv(a)))
        stopifnot(identical(err(setGraphicsEventEnv(a, {dev.set(a); new.env()})), unsupported))
        stopifnot(identical(err(setGraphicsEventEnv(a, {dev.off(a); new.env()})), "invalid device"))
        stopifnot(identical(err(getGraphicsEventEnv(a)), "invalid device"))
        stopifnot(is.null(getGraphicsEventEnv(b)), identical(dev.cur(), b))
        invisible(dev.off(b))
    "#,
        )
        .unwrap();
}

#[test]
fn log_axes_survive_nested_devices_and_independent_sessions() {
    let barrier = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        for axis in ["x", "y"] {
            let barrier = &barrier;
            scope.spawn(move || {
                let mut session = Session::new();
                let setup = session.eval_script(&format!(
                    r#"
                    pdf(NULL)
                    plot.new()
                    plot.window(c(1,100),c(1,1000),log="{axis}")
                    state <- function() par(c("xlog","ylog","usr","xaxp","yaxp"))
                    saved <- state()
                "#
                ));
                barrier.wait();
                setup.unwrap();
                let mut nested = Session::new();
                nested
                    .eval_script("pdf(NULL); plot.new(); plot.window(1:2,1:2)")
                    .unwrap();
                session
                    .eval_script(&format!(
                        r#"
                    stopifnot(identical(state(),saved), saved$xlog == ("{axis}" == "x"),
                              saved$ylog == ("{axis}" == "y"))
                    a <- dev.cur()
                    withDevice <- function(callback) {{
                        pdf(NULL)
                        plot.new()
                        plot.window(c(-10,10), c(1,1000), log="y")
                        b <- dev.cur()
                        callback(b)
                        stopifnot(identical(dev.cur(),a), identical(state(),saved))
                    }}
                    withDevice(function(b) {{ dev.set(a); dev.off(b) }})
                    withDevice(function(b) dev.off(b))
                    invisible(dev.off())
                "#
                    ))
                    .unwrap();
            });
        }
    });
}
