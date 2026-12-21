use r_base::session::Session;
use r_graphics_engine::{Color, DrawOperation, FontFace};

#[test]
fn inline_axis_parameters_are_checked_and_scoped() {
    Session::try_new().expect("initialize session").eval_script(r##"
pdf(NULL)
err <- function(x) tryCatch({force(x);""},error=conditionMessage)
stopifnot(identical(err(axis(1)),"plot.new has not been called yet"))
plot.new()
prev <- par(c("las","cex.axis","font.axis","col.axis","mgp","xaxt","tck","tcl"))
stopifnot(identical(err(axis(1,las=4)), 'invalid value specified for graphical parameter "las"'),
          identical(err(axis(1,cex.axis=0)), 'invalid value specified for graphical parameter "cex.axis"'),
          identical(err(axis(1,font.axis=-1)), 'invalid value specified for graphical parameter "font.axis"'),
          identical(err(axis(1,col.axis=1:2)), 'graphical parameter "col.axis" has the wrong length'),
          identical(err(axis(1,mgp=c(0,NA,1))), 'invalid value specified for graphical parameter "mgp"'),
          identical(err(axis(1,mgp=1:2)), 'graphical parameter "mgp" has the wrong length'),
          identical(err(axis(1,tck=numeric())), 'graphical parameter "tck" has the wrong length'),
          identical(err(axis(1,yaxt="invalid")), 'invalid value specified for graphical parameter "yaxt"'),
          identical(err(axis(1,adj=2)), 'invalid value specified for graphical parameter "adj"'),
          identical(err(axis(1,font="1")), "invalid font specification"),
          identical(err(axis(1,lwd=Inf)), "'lwd' must be non-negative and finite"))
axis(1,at=c(.25,.75),labels=c("quarter","three-quarters"),lty=2,lwd=2,lwd.ticks=1,cex.axis=1.5,col.axis="blue",font.axis=3,las=2)
stopifnot(identical(prev,par(names(prev))))
invisible(dev.off())
"##).unwrap();
}

#[test]
fn axis_retains_tick_and_axis_line_widths_dashes_and_label_style() {
    let mut session = Session::try_new().expect("initialize session");
    session.eval_script(r#"
        plot.new()
        axis(1,at=c(.25,.75),labels=c("quarter","three-quarters"),lty=2,lwd=2,lwd.ticks=1,cex.axis=1.5,col.axis="blue",font.axis=3,las=2)
    "#).unwrap();
    let ops = session.heap.graphics.scene().operations();
    for width in [1., 2.] {
        assert!(ops.iter().any(|op| matches!(op,DrawOperation::Path(p) if p.stroke.width==width && p.stroke.dash_pattern.as_ref().is_some_and(|d|d.intervals==[4.*width,4.*width]))));
    }
    assert!(ops.iter().any(|op|matches!(op,DrawOperation::Text{text,params,..} if text=="quarter" && params.font_size==18. && params.text_color==Color::BLUE && params.font_face==FontFace::Italic && params.text_angle==90.)));
}

#[test]
fn reversed_log_axis_keeps_label_permutation_and_skips_missing_and_overlapping_text() {
    let mut session = Session::try_new().expect("initialize session");
    session.eval_script(r#"
        plot.new()
        plot.window(xlim=c(100,1),ylim=c(0,4),log="x")
        ticks <- axis(1,at=c(100,10,1,5,NaN),labels=c("hundred",NA,"one","five","nan"),padj=c(.1,.5))
        stopifnot(identical(ticks,c(1,5,10,100,NaN)))
        axis(3,at=c(1,1.01,1.02,5,50),las=2,outer=TRUE,tcl=-.4,mgp=c(3,1,.5))
    "#).unwrap();
    let labels: Vec<_> = session
        .heap
        .graphics
        .scene()
        .operations()
        .iter()
        .filter_map(|op| {
            if let DrawOperation::Text {
                text,
                position,
                params,
            } = op
            {
                Some((text.as_str(), position.x, params.text_angle))
            } else {
                None
            }
        })
        .collect();
    let text: Vec<_> = labels.iter().map(|entry| entry.0).collect();
    assert_eq!(text, ["hundred", "five", "one", "50.00", "5.00", "1.02"]);
    for (line, angle) in labels.as_chunks::<3>().0.iter().zip([0., 90.]) {
        assert!(line.windows(2).all(|pair| pair[0].1 < pair[1].1));
        assert!(line.iter().all(|entry| entry.2 == angle));
    }
}

#[test]
fn inline_tick_intervals_are_validated_for_both_axes_and_scoped_to_one_call() {
    Session::try_new().expect("initialize session").eval_script(r#"
pdf(NULL)
plot.new()
err <- function(x) tryCatch({force(x); ""}, error=conditionMessage)
prev <- par(c("xaxp", "yaxp"))
stopifnot(
    identical(axis(1, xaxp=c(0,1,4)), c(0,.25,.5,.75,1)),
    identical(axis(4, yaxp=c(1,0,2.75), xaxp=c(2,6,2)), c(0,.5,1)),
    identical(axis(3, at=.5, xaxp=c(0,1,2)), .5),
    identical(err(axis(1, at=.5, xaxp=1:2)), 'graphical parameter "xaxp" has the wrong length'),
    identical(err(axis(1, yaxp=c(0,1,0))), 'invalid value specified for graphical parameter "yaxp"'),
    identical(err(axis(1, xaxp=c(0,1,2147483647))), "negative length vectors are not allowed"),
    identical(err(axis(1, xaxs="z")), 'invalid value specified for graphical parameter "xaxs"'),
    identical(par(names(prev)), prev)
)
plot.window(xlim=c(1,100), ylim=c(0,1), log="x")
stopifnot(
    identical(axis(3, xaxp=c(1,100,1)), c(1,10,100)),
    identical(axis(1, xaxp=c(1,100,-2)), c(1,50.5,100)),
    identical(err(axis(2, xaxp=c(1,100,5))), 'invalid value specified for graphical parameter "xaxp"')
)
invisible(dev.off())
"#).unwrap();
}

#[test]
fn axis_coercion_preserves_missing_ticks_and_warns_once_per_vector() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
pdf(NULL)
plot.new()
warnings <- character()
ticks <- withCallingHandlers(
    axis("0x1", at=c("1","0x1p-1","NaN",NA,"","bad","oops")),
    warning=function(w) {
        warnings <<- c(warnings, conditionMessage(w))
        invokeRestart("muffleWarning")
    }
)
stopifnot(
    identical(warnings, "NAs introduced by coercion"),
    identical(ticks, c(.5,1,NaN,NA,NA,NA,NA)),
    identical(axis(1, at=list("1",.5,0L)), c(0,.5,1)),
    identical(axis(1, at=as.raw(1:0)), c(0,1)),
    identical(axis(1, at=.5, tick="FALSE", lwd=Inf), .5),
    identical(tryCatch(axis(NA), error=conditionMessage), "invalid axis number -2147483648")
)
invisible(dev.off())
"#,
        )
        .unwrap();
}

#[test]
fn axis_renders_raw_and_complex_labels_and_skips_missing_values() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r#"
        plot.new()
        axis(1, at=c(0,.5,1), labels=as.raw(c(1,10,255)))
        axis(2, at=c(0,.5,1), labels=c(1i,NA_complex_,3-2i))
    "#,
        )
        .unwrap();
    let labels: Vec<_> = session
        .heap
        .graphics
        .scene()
        .operations()
        .iter()
        .filter_map(|op| match op {
            DrawOperation::Text { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(labels, ["01", "0a", "ff", "0+1i", "3-2i"]);
}
