use r_base::session::Session;

fn eval_ok(session: &mut Session, code: &str) {
    let mut out = Vec::new();
    let mut err = Vec::new();
    let ok = session.eval_to_streams(code, &mut out, &mut err);
    assert!(ok.is_ok(), "eval_to_streams io error: {ok:?}");
    let ok = ok.unwrap_or(false);
    assert!(
        ok,
        "eval failed for:\n{code}\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out),
        String::from_utf8_lossy(&err)
    );
}

#[test]
fn portable_base_helpers_match_gnu_r() {
    let mut session = Session::try_new().expect("initialize session");
    eval_ok(
        &mut session,
        r#"
        stopifnot(
            identical(base::.LC.categories, c(
                "LC_ALL", "LC_COLLATE", "LC_CTYPE", "LC_MONETARY",
                "LC_NUMERIC", "LC_TIME", "LC_MESSAGES", "LC_PAPER", "LC_MEASUREMENT"
            )),
            identical(base::.noGenerics, TRUE),
            identical(base::.sys.timezone, NA_character_),
            is.matrix(base::.S3_methods_table),
            identical(colnames(base::.S3_methods_table), c("generic", "class")),
            nrow(base::.S3_methods_table) > 10L,
            identical(base::.makeMessage("a", 1L, appendLF = TRUE), "a1\n"),
            identical(base::.makeMessage(), ""),
            grepl("masked from pkg", base::.maskedMsg("foo", "pkg", FALSE)),
            grepl("masked _by_ pkg", base::.maskedMsg(c("a", "b"), "pkg", TRUE)),
            identical(base::..getNamespace("base", "test"), .BaseNamespaceEnv),
            inherits(base::.dynLibs(), "DLLInfoList"),
            length(base::.TAOCP1997init(1L)) == 100L,
            is.integer(base::.TAOCP1997init(1L)),
            identical(base::.expand_R_libs_env_var("%%-%a"), paste0("%-", R.version$arch)),
            is.function(base::.First.sys),
            is.function(base::.OptRequireMethods),
            is.function(base::.Script),
            is.function(base::.detach),
            is.function(base::.getRequiredPackages),
            is.function(base::.getRequiredPackages2),
            grepl("defunct", tryCatch(base::.__H__.cbind(1), error = conditionMessage)),
            grepl("defunct", tryCatch(base::.__H__.rbind(1), error = conditionMessage))
        )

        # .signalSimpleWarning supports muffleWarning restart
        caught <- NULL
        withCallingHandlers(
            base::.signalSimpleWarning("hello warn", quote(test_call())),
            warning = function(w) {
                caught <<- conditionMessage(w)
                invokeRestart("muffleWarning")
            }
        )
        stopifnot(identical(caught, "hello warn"))

        # .tryResumeInterrupt invokes resume restart when active
        resumed <- withRestarts(
            { base::.tryResumeInterrupt(); FALSE },
            resume = function() TRUE
        )
        stopifnot(isTRUE(resumed))
        "#,
    );
}

#[test]
fn grid_package_100pct_exports_and_compositing_work() {
    let mut session = Session::try_new().expect("initialize session");
    eval_ok(
        &mut session,
        r#"
        library(grid)

        # Verify all 44 newly completed grid exports exist
        expected <- c(
            "as.mask", "as.path", "linearGradient", "radialGradient", "pattern",
            "strokeGrob", "grid.stroke", "fillGrob", "grid.fill", "fillStrokeGrob", "grid.fillStroke",
            "groupGrob", "grid.group", "defineGrob", "grid.define", "useGrob", "grid.use",
            "groupTranslate", "groupScale", "groupRotate", "groupShear", "groupFlip",
            "defnTranslate", "defnScale", "defnRotate",
            "useTranslate", "useScale", "useRotate",
            "viewportTranslate", "viewportScale", "viewportRotate", "viewportTransform",
            "glyphGrob", "grid.glyph", "bezierPoints", "xsplinePoints",
            "grid.cap", "grid.locator", "showGrob",
            "grid.strip", "grid.panel", "grid.multipanel", "grid.plot.and.legend", "layout.torture"
        )
        ns_exports <- ls("package:grid", all.names = TRUE)
        missing_syms <- setdiff(expected, ns_exports)
        stopifnot(length(missing_syms) == 0L, length(ns_exports) >= 249L)

        # Gradients, patterns, masks, paths, and stroke/fill grobs
        lg <- linearGradient(c("red", "blue"))
        rg <- radialGradient(c("white", "black"))
        pt <- pattern(circleGrob(r = 0.2))
        mk <- as.mask(rectGrob())
        gp <- as.path(circleGrob())
        stopifnot(
            inherits(lg, "GridLinearGradient"),
            inherits(rg, "GridRadialGradient"),
            inherits(pt, "GridTilingPattern"),
            inherits(mk, "GridMask"),
            inherits(gp, "GridPath"),
            inherits(strokeGrob(rectGrob()), "GridStroke"),
            inherits(strokeGrob(gp), "GridStroke"),
            inherits(fillGrob(rectGrob()), "GridFill"),
            inherits(fillGrob(gp), "GridFill"),
            inherits(fillStrokeGrob(rectGrob()), "GridFillStroke"),
            inherits(fillStrokeGrob(gp), "GridFillStroke")
        )

        # Affine group transforms match exact 3x3 matrices
        stopifnot(
            identical(groupTranslate(2, 3)[3L, 1:2], c(2, 3)),
            identical(diag(groupScale(2, 4)), c(2, 4, 1)),
            identical(diag(groupFlip(TRUE, FALSE)), c(-1, 1, 1)),
            all.equal(groupRotate(90)[1L, 1:2], c(0, 1)) == TRUE,
            identical(groupShear(0.5, 0.25)[2L, 1L], 0.5),
            identical(groupShear(0.5, 0.25)[1L, 2L], 0.25)
        )

        # Unit arithmetic via Ops.unit
        u_diff <- unit(1, "npc") - unit(1.5, "lines")
        u_scaled <- 2 * unit(3, "cm")
        stopifnot(is.unit(u_diff), is.unit(u_scaled), identical(as.numeric(unclass(u_scaled)), 6))

        # X-spline and Bezier curve evaluation
        grid.newpage()
        xs <- xsplineGrob(c(0.1, 0.5, 0.9), c(0.1, 0.9, 0.1), shape = 1)
        xpts <- xsplinePoints(xs)
        stopifnot(is.unit(xpts$x), is.unit(xpts$y), length(xpts$x) > 3L)

        bz <- bezierGrob(c(0.1, 0.3, 0.7, 0.9), c(0.1, 0.9, 0.9, 0.1))
        bpts <- bezierPoints(bz)
        stopifnot(is.unit(bpts$x), is.unit(bpts$y), length(bpts$x) == 25L)

        # Compositing define/use/group, stroke/fill, and high-level layout helpers draw cleanly
        grid.define(circleGrob(r = 0.2), name = "mygrp")
        grid.use("mygrp")
        grid.group(rectGrob(width = 0.3, height = 0.3), op = "over", dst = circleGrob(r = 0.2))
        grid.stroke(rectGrob(width = 0.4, height = 0.4))
        grid.fill(circleGrob(r = 0.1))
        grid.fillStroke(gp)
        showGrob(rectGrob())
        grid.strip()
        grid.multipanel(nplots = 2L, nrow = 1L, ncol = 2L)
        grid.plot.and.legend()
        layout.torture()
        # Viewport / defn / use transform helpers + glyphGrob
        fake_grp <- list(xy = list(x = 1, y = 2), xyin = list(x = 1, y = 2), wh = c(2, 3), r = 0)
        stopifnot(
            identical(dim(viewportTransform(fake_grp)), c(3L, 3L)),
            identical(dim(viewportTranslate(fake_grp)), c(3L, 3L)),
            identical(dim(viewportScale(fake_grp)), c(3L, 3L)),
            identical(dim(viewportRotate(fake_grp)), c(3L, 3L)),
            inherits(glyphGrob(list()), "glyphgrob"),
            is.null(grid.cap()),
            is.null(grid.locator())
        )
        "#,
    );
}
