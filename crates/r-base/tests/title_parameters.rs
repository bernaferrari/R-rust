#![forbid(unsafe_code)]
use r_base::session::Session;
use r_graphics_engine::{DrawOperation, FontFace, TextAnchor};

#[test]
fn title_validates_inline_and_list_arguments_without_mutating_par() {
    Session::try_new().expect("initialize session").eval_script(r##"
pdf(NULL,width=7,height=7)
err <- function(x) tryCatch({force(x);""},error=conditionMessage)
stopifnot(identical(err(title("before")), "plot.new has not been called yet"))
plot.new()
before <- par(c("adj","cex.main","col.main","font.main","mgp"))
stopifnot(identical(err(title("x",adj=2)), 'invalid value specified for graphical parameter "adj"'),
          identical(err(title("x",font.main=0)), 'invalid value specified for graphical parameter "font.main"'),
          identical(err(title("x",cex.main=0)), 'invalid value specified for graphical parameter "cex.main"'),
          identical(err(title("x",col.main="not-a-color")), "invalid color name 'not-a-color'"),
          identical(err(title("x",mgp=1:2)), 'graphical parameter "mgp" has the wrong length'),
          identical(err(title(list("x",bogus=TRUE))), 'invalid graphics parameter'),
          identical(err(.External.graphics(graphics:::C_title, "x")), "too few arguments"))
out <- withVisible(title(main=list(c("first","second"),font=3,col="red",cex=2),
                         sub="third",xlab=quote(x[1]),ylab=quote(y[2]),line=2,
                         adj=0,col.main="blue",font.main=1,cex.main=1))
stopifnot(is.null(out$value),!out$visible)
out <- withVisible(.External.graphics(graphics:::C_title, "label",NULL,NULL,NULL,NA,FALSE))
stopifnot(is.null(out$value),out$visible,identical(before,par(names(before))))
invisible(dev.off())
"##).unwrap();
}

#[test]
fn title_styles_and_offsets_are_retained_by_plot_and_registered_call() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r##"
    plot(1:3, main=list(c("first","second"),font=3,cex=2,col="red"),
        col.main="blue",font.main=1,cex.main=1,adj=0,ylab="vertical")
    .External.graphics(graphics:::C_title,"outer",NULL,NULL,NULL,1,TRUE,adj=1,col.main="blue")
    "##,
        )
        .unwrap();
    let layout = session.heap.graphics.layout.regions();
    let ops = session.heap.graphics.scene().operations();
    let find = |name: &str| {
        ops.iter()
            .find_map(|op| match op {
                DrawOperation::Text {
                    text,
                    position,
                    params,
                } if text == name => Some((position, params)),
                _ => None,
            })
            .unwrap()
    };
    let (first, style) = find("first");
    assert_eq!(style.font_face, FontFace::Italic);
    assert_eq!(style.font_size, 24.);
    assert_eq!(
        (style.text_color.r, style.text_color.g, style.text_color.b),
        (255, 0, 0)
    );
    assert_eq!(style.text_anchor, TextAnchor::Adjust(0.));
    assert_eq!(first.x, layout.plot[0] as f32);
    assert!((find("second").0.y - first.y - 14.4).abs() < 0.01);
    assert_eq!(find("vertical").1.text_angle, 90.);
    let (outer, style) = find("outer");
    assert_eq!(outer.x, layout.inner[2] as f32);
    assert_eq!(style.text_color.b, 255);
    assert_eq!(style.text_anchor, TextAnchor::Adjust(1.));
}
