use r_base::session::Session;

#[test]
fn event_environment_rechecks_the_requested_device_after_lazy_arguments() {
    let mut session = Session::try_new().expect("initialize session");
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
                let mut session = Session::try_new().expect("initialize session");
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
                let mut nested = Session::try_new().expect("initialize session");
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
#[test]
fn device_bindings_follow_open_switch_and_close_in_both_base_frames() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        for (e in list(baseenv(), asNamespace("base"))) {
            stopifnot(environmentIsLocked(e),bindingIsLocked("sum", e),
                      !bindingIsLocked(".Device",e), !bindingIsLocked(".Devices",e))
        }
        saved <- .Devices
        pdf(NULL)
        a <- dev.cur()
        pdf(NULL)
        b <- dev.cur()
        stopifnot(identical(.Device,"pdf"), identical(typeof(saved),"pairlist"),
                  identical(saved[[3]],"pdf"))
        invisible(dev.set(a))
        invisible(dev.off(b))
        stopifnot(identical(saved[[3]],""), identical(saved[[2]],"pdf"))
        invisible(dev.off(a))
        stopifnot(identical(.Device,"null device"), identical(saved[[2]],""),
                  identical(baseenv()$.Devices, get(".Devices", asNamespace("base"))))
    "#,
        )
        .unwrap();
}

#[test]
fn locked_device_name_rejects_new_devices_without_changing_state() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        lockBinding(".Device",baseenv())
        problem <- tryCatch(pdf(NULL),error=conditionMessage)
        stopifnot(identical(problem, "cannot change value of locked binding for '.Device'"),
                  bindingIsLocked(".Device",baseenv()),unname(dev.cur()) == 1L)
        unlockBinding(".Device", baseenv())
        lockBinding(".Devices",baseenv())
        pdf(NULL)
        stopifnot(bindingIsLocked(".Devices",baseenv()), identical(.Devices[[2]], "pdf"))
        invisible(dev.off())
    "#,
        )
        .unwrap();
}

#[test]
fn frame_advances_panels_and_preserves_the_palette() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
par(mfrow=c(2,2))
cols <- palette()
frame()
stopifnot(identical(par("mfg")[1:2], c(1L,1L)),
          identical(par("usr"), c(-.04,1.04,-.04,1.04)))
x <- frame()
stopifnot(is.null(x), identical(par("mfg")[1:2], c(1L,2L)), identical(palette(),cols))
msg <- tryCatch(.External2(graphics:::C_plot_new,1),error=conditionMessage)
stopifnot(identical(msg,"Incorrect number of arguments (1), expecting 0 for 'C_plot_new'"))
"#,
        )
        .expect("frame advances panels and preserves the palette");
}

#[test]
fn scene_overflow_is_recoverable_without_a_truncated_page() {
    use r_graphics_engine::Scene;
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script("pdf(NULL); plot.new(); plot.window(0:1,0:1)")
        .unwrap();
    *session.heap.graphics.scene_mut() = Scene::with_byte_limit(504, 504, 1);
    let failure = session.eval_script("points(0.5,0.5)").unwrap_err();
    assert!(
        failure
            .to_string()
            .contains("retained graphics scene exceeds byte limit"),
        "{failure}"
    );
    assert!(session.heap.graphics.scene().operations().is_empty());
    session
        .eval_script("dev.off(); pdf(NULL); plot.new(); plot.window(0:1,0:1); points(0.5,0.5)")
        .unwrap();
    assert!(!session.heap.graphics.scene().operations().is_empty());
}

#[test]
fn ask_new_page_shares_per_device_state_with_par() {
    let mut session = Session::try_new().expect("initialize session");
    session.eval_script(r#"
        graphics.off()
        options(device=function(...) pdf(NULL),device.ask.default=FALSE)
        ask <- grDevices::devAskNewPage
        stopifnot(identical(withVisible(ask()),list(value=FALSE,visible=TRUE)),
                  dev.cur()>1L, identical(withVisible(ask(TRUE)),list(value=FALSE,visible=FALSE)),
                  par("ask"))
        a <- dev.cur()
        pdf(NULL)
        stopifnot(!ask(), !ask("T"), ask(), ask(0), !par("ask"))
        for (x in list(NA,logical(),"wat",list(TRUE))) {
          stopifnot(identical(tryCatch(ask(x),error=conditionMessage),"invalid 'ask' argument"), !ask())
        }
        stopifnot(!ask(1:2), ask(1i), ask(as.raw(0)), !ask())
        invisible(dev.off())
        stopifnot(identical(dev.cur(),a), ask())
        invisible(par(ask=FALSE))
        stopifnot(!ask())
        options(device.ask.default=TRUE)
        pdf(NULL)
        stopifnot(ask(), par("ask"))
        invisible(dev.off())
        stopifnot(!ask())
        options(device.ask.default=NA)
        msg <- tryCatch(pdf(NULL),warning=conditionMessage)
        stopifnot(identical(msg,'invalid value for "device.ask.default", using FALSE'))
        graphics.off()
    "#).unwrap();
}
