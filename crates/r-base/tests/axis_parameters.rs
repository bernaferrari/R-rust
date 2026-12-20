use r_base::session::Session;
use r_graphics_engine::{Color, DrawOperation, FontFace};

#[test]
fn inline_axis_parameters_are_checked_and_scoped() {
    Session::new().eval_script(r##"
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
    let mut session = Session::new();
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
    let mut session = Session::new();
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
