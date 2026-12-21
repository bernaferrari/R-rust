use r_runtime::embed::PureSession;

#[test]
fn png_before_first_frame_matches_gnu_for_all_units() {
    let controls = include_str!("fixtures/grconvert-before-plot/controls.R");
    for (setup, expected) in [
        (
            "png(tempfile(fileext='.png'), width=504, height=504)",
            include_str!("fixtures/grconvert-before-plot/controls.out"),
        ),
        (
            "png(tempfile(fileext='.png'), width=504, height=504); par(cex=1.2)",
            include_str!("fixtures/grconvert-before-plot/cex_only.out"),
        ),
        (
            "png(tempfile(fileext='.png'), width=240, height=180); par(mar=c(1,1.2,1,1), oma=rep(.5,4), cex=1.2, mex=.8)",
            include_str!("fixtures/grconvert-before-plot/nonsquare.out"),
        ),
    ] {
        let code = format!("{setup}\n{controls}\ncat(preplot_result, sep='\\n')");
        assert_eq!(
            PureSession::try_new()
                .expect("initialize session")
                .eval_output(&code)
                .unwrap(),
            expected,
            "{setup}"
        );
    }
}

#[test]
fn png_character_units_follow_gnu_frame_resets() {
    let controls = include_str!("fixtures/grconvert-after-plot/controls.R");
    let code = format!(
        "png(tempfile(fileext='.png'), width=504, height=504)\n{controls}\ncat(postplot_result, sep='\\n')"
    );
    assert_eq!(
        PureSession::try_new()
            .expect("initialize session")
            .eval_output(&code)
            .unwrap(),
        include_str!("fixtures/grconvert-after-plot/controls.out")
    );
}

#[test]
fn native_entries_and_public_unit_matching_before_plot() {
    let code = r#"
pdf(NULL,width=8,height=6,pointsize=15)
probe <- function(expr) tryCatch(cat(paste(force(expr),collapse=","),"\n",sep=""),error=function(e)cat("error|",conditionMessage(e),"\n",sep=""))
probe(.External.graphics(graphics:::C_convertX, 1,1L,1L))
probe(.External(graphics:::C_convertY, 1,1L,1L))
probe(.External(graphics:::C_convertY, 1L,1L,1L))
probe(grconvertX(1,"bad","device"))
probe(grconvertX(1,"n","device"))
probe(grconvertX(1,"","device"))
probe(grconvertY(y=1,from="ch",to="dev"))
probe(grconvertX(1,13L,1L))
probe(grconvertX(1))
probe(grconvertY(1))
probe(grconvertX(1,"user","device"))
probe(grconvertY(1,"user","device"))
probe(grconvertX(1,"chars","device"))
probe(grconvertY(1,"chars","device"))
invisible(dev.off())
"#;
    assert_eq!(
        PureSession::try_new()
            .expect("initialize session")
            .eval_output(code)
            .unwrap(),
        concat!(
            "1\n",
            "1\n",
            "error|invalid 'x' argument\n",
            "error|invalid 'from' argument\n",
            "error|invalid 'from' argument\n",
            "error|invalid 'from' argument\n",
            "18\n",
            "error|invalid 'from' argument\n",
            "NaN\n",
            "NaN\n",
            "0\n",
            "0\n",
            "18\n",
            "18\n",
        )
    );
}

#[test]
fn registered_coordinates_keep_attributes_across_gc() {
    let code = r#"
pdf(NULL,width=8,height=6,pointsize=15)
x <- structure(c(.5,1), names=c("a","b"), extra="ok")
z <- .External.graphics(graphics:::C_convertX,x,{gc();2L},{gc();1L})
cat(names(z),attr(z,"extra"),z,x,"\n")
cat(is.null(attributes(grconvertX(x,"ndc","device"))),"\n")
for (unit in c(3L,5L,9L,11L)) {
  cat(unit, .External(graphics:::C_convertY,1,unit,1L), .External(graphics:::C_convertY,1,1L,unit), "\n")
}
invisible(dev.off())
"#;
    assert_eq!(
        PureSession::try_new()
            .expect("initialize session")
            .eval_output(code)
            .unwrap(),
        concat!(
            "a b ok 288 576 0.5 1 \n",
            "TRUE \n",
            "3 -18 -0.05555556 \n",
            "5 450 -23.94444 \n",
            "9 73.8 5.044444 \n",
            "11 376.2 -19.84444 \n",
        )
    );
}

#[test]
fn log_and_inline_parameters_use_the_current_device_scale() {
    let code = r#"
pdf(NULL,width=8,height=6,pointsize=15)
emit <- function(stage) {
  z <- c(grconvertX(1, "chars", "device"), grconvertY(1, "chars", "device"),
         grconvertX(1, "lines", "device"), grconvertY(1, "lines", "device"),
         grconvertX(72, "device", "chars"), grconvertY(72, "device", "lines"))
  cat(stage, paste(sprintf("%.8g", z), collapse=","), "\n", sep="|")
}
emit("device")
par(cex=1.2, mex=.8)
emit("resize")
plot.new()
emit("frame")
plot.window(c(1,100),c(100,1),log="xy",xaxs="i",yaxs="i")
emit("window")
cat(sprintf("%.7g", c(grconvertX(c(1,10,100), "user", "device"), grconvertY(c(1,10,100), "user", "device"))), "\n")
par(cex=.75, mex=1.3)
emit("resize-again")
par(mfrow=c(2,2))
emit("mfrow")
plot(1:3,cex=3, panel.first=emit("first"),panel.last=emit("last"))
text(1,1,"text",cex=2)
invisible(strwidth("text", cex=3))
emit("drawn")
par(usr=c(-1,1,-2,2))
cat(sprintf("%.7g",c(grconvertX(c(0,.5,1),"npc","user"),grconvertY(c(0,.5,1),"npc","user"))),"\n")
par(mfcol=c(1,3))
emit("mfcol")
invisible(dev.off())
"#;
    assert_eq!(
        PureSession::try_new()
            .expect("initialize session")
            .eval_output(code)
            .unwrap(),
        concat!(
            "device|18,18,18,18,4,4|\n",
            "resize|21.6,21.6,17.28,17.28,3.3333333,4.1666667|\n",
            "frame|21.6,21.6,17.28,17.28,3.3333333,4.1666667|\n",
            "window|21.6,21.6,17.28,17.28,3.3333333,4.1666667|\n",
            "70.848 305.28 539.712 361.152 224.64 88.128 \n",
            "resize-again|13.5,13.5,17.55,17.55,5.3333333,4.1025641|\n",
            "mfrow|14.94,14.94,14.94,14.94,4.8192771,4.8192771|\n",
            "first|14.94,14.94,14.94,14.94,4.8192771,4.8192771|\n",
            "last|14.94,14.94,14.94,14.94,4.8192771,4.8192771|\n",
            "drawn|14.94,14.94,14.94,14.94,4.8192771,4.8192771|\n",
            "-1 0 1 -2 0 2 \n",
            "mfcol|11.88,11.88,11.88,11.88,6.0606061,6.0606061|\n",
        )
    );
}

#[test]
fn host_surface_converts_before_drawing_without_creating_a_page() {
    let controls = include_str!("fixtures/grconvert-before-plot/controls.R");
    let code = format!("{controls}\ncat(preplot_result, sep='\\n')");
    let result = PureSession::try_new()
        .expect("initialize session")
        .eval_interactive(&code, 504, 504)
        .unwrap();
    assert_eq!(
        result.output,
        include_str!("fixtures/grconvert-before-plot/controls.out")
    );
    assert!(result.png.is_none());
}

#[test]
fn conversion_uses_the_device_selected_after_callbacks_and_gc() {
    let code = r#"
options(device=function(){gc();pdf(NULL,width=8,height=6,pointsize=15)})
printit <- function(x) cat(paste(sprintf("%.7g", x),collapse=","),"\n",sep="")
printit(.External.graphics(graphics:::C_convertX, c(.5, 1), {gc();2L}, 1L))
printit(grconvertY(c(.25,.5), "ndc", "device"))
plot.new()
plot.window(c(0,4),c(0,2),xaxs="i",yaxs="i")
printit(grconvertX(1:3,"user","device"))
old <- dev.cur()
printit(.External.graphics(graphics:::C_convertX, c(.5, 1), {gc();pdf(NULL,width=4,height=4);2L}, 1L))
printit(grconvertY(c(.25,.5), "ndc", "device"))
printit(grconvertX(c(.25,.5), "user", "device"))
invisible(dev.set(old))
printit(grconvertX(1:3,"user","device"))
printit(tryCatch(.External(graphics:::C_convertX,1,2L,{gc();stop("trigger")}),error=function(e)as.numeric(identical(conditionMessage(e),"trigger"))))
printit(grconvertX(1:3,"user","device"))
invisible(dev.off())
invisible(dev.off())
"#;
    assert_eq!(
        PureSession::try_new()
            .expect("initialize session")
            .eval_output(code)
            .unwrap(),
        "288,576\n108,216\n189.9,306,422.1\n144,288\n72,144\n0,0\n189.9,306,422.1\n1\n189.9,306,422.1\n"
    );
}
