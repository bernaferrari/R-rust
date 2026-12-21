#![forbid(unsafe_code)]
use r_base::session::Session;
use r_graphics_engine::{Color, DrawOperation, PathCommand};

#[test]
fn xspline_samples_physical_geometry_for_queries_and_retained_paths() {
    let mut s = Session::try_new().expect("initialize session");
    s.eval_script(
        r#"
pdf(NULL)
plot.new()
plot.window(0:1,0:1)
x <- c(.1,.32,.5,.95)
y <- c(.2,.6,.85,.1)
z <- xspline(x,y,shape=.5,draw=FALSE)
stopifnot(identical(names(z),c("x","y")),length(z$x)==84L,
          abs(z$x[42]-0.440217956)<1e-9,abs(z$y[42]-0.758858821)<1e-9)
z <- xspline(x,y,shape=-.5,draw=FALSE,repEnds=FALSE)
stopifnot(length(z$x)==24L,abs(z$x[12]-0.397928056)<1e-9)
stopifnot(identical(tryCatch(xspline(1,1),error=conditionMessage),
                    "there must be at least two control points"))
xspline(x,y,shape=.5,open=FALSE,col={gc();"red"},border="blue")
"#,
    )
    .unwrap();
    let paths = s
        .heap
        .graphics
        .scene()
        .operations()
        .iter()
        .filter_map(|op| match op {
            DrawOperation::Path(p) => Some(p),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(paths.len(), 1);
    assert_eq!(paths[0].commands.len(), 111);
    assert_eq!(paths[0].commands.last(), Some(&PathCommand::Close));
    assert_eq!(paths[0].fill, Color::RED);
    assert_eq!(paths[0].stroke.color, Color::BLUE);
}
