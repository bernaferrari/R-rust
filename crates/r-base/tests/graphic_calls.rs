#![forbid(unsafe_code)]
use r_base::session::Session;
use r_graphics_engine::{Color, DrawOperation, PathCommand};
#[test]
fn positional_registered_calls_draw_once_in_the_callers_scene() {
    let mut s = Session::try_new().expect("initialize session");
    s.eval_script(r#"
plot.new()
plot.window(c(0,100),c(0,10))
k <- 0L
arg <- function(v){gc(); k <<- k+1L;v}
invisible(.External.graphics(graphics:::C_arrows,20,2,80,8,.25,30,2L,arg("red"),1,1))
invisible(.External.graphics(graphics:::C_raster,arg(as.raster(matrix(c("red","blue"),1))),0,0,5,5,0,TRUE))
invisible(.External.graphics(graphics:::C_text,list(50,5),arg("Test"),NULL,NULL,.5,NULL,1,"blue",1,srt=45))
invisible(.External.graphics(graphics:::C_mtext,arg(c("Bottom","Left")),1:2,0,FALSE,NA_real_,NA_real_,NA_real_,1,"red",1))
stopifnot(identical(k,4L))
"#).unwrap();
    let ops = s.heap.graphics.scene().operations();
    let path = ops
        .iter()
        .find_map(|op| match op {
            DrawOperation::Path(p) => Some(p),
            _ => None,
        })
        .unwrap();
    assert_eq!(path.stroke.color, Color::RED);
    let [
        _,
        _,
        PathCommand::MoveTo(a, b),
        PathCommand::LineTo(x, y),
        PathCommand::LineTo(c, d),
    ] = path.commands.as_slice()
    else {
        panic!("missing arrowhead")
    };
    assert!(((a - x).hypot(b - y) - 18.).abs() < 1e-4);
    assert!(((c - x).hypot(d - y) - 18.).abs() < 1e-4);
    assert!(ops.iter().any(
        |op| matches!(op,DrawOperation::DrawImage{image,..} if image.width()==2&&image.height()==1)
    ));
    let labels = ops
        .iter()
        .filter_map(|op| match op {
            DrawOperation::Text { text, params, .. } => Some((text.as_str(), params.text_angle)),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(labels, [("Test", 45.), ("Bottom", 0.), ("Left", 90.)]);
}

#[test]
fn invalid_native_layers_leave_no_partial_marks() {
    let mut s = Session::try_new().expect("initialize session");
    s.eval_script(r#"
plot.new()
msg <- function(x) tryCatch({force(x);"unexpected success"},error=conditionMessage)
stopifnot(identical(msg(.External.graphics(graphics:::C_arrows,0,0,1,1,-1,30,2,"red",1,1)),"invalid arrow head length"),
          identical(msg(.External.graphics(graphics:::C_raster,matrix(character(),0,0),0,0,1,1,0,TRUE)),"Empty raster"),
          identical(msg(.External.graphics(graphics:::C_text,list(1,c(1,2)),"x",NULL,NULL,.5,NULL,1,"red",1)),"'x' and 'y' lengths differ in text()"),
          identical(msg(.External.graphics(graphics:::C_mtext,"x",integer(),0,FALSE,NA,NA,NA,1,"red",1)),"zero-length 'side' specified"))
"#).unwrap();
    assert!(
        !s.heap
            .graphics
            .scene()
            .operations()
            .iter()
            .any(|op| matches!(
                op,
                DrawOperation::Path(_)
                    | DrawOperation::DrawImage { .. }
                    | DrawOperation::Text { .. }
            ))
    );
}

#[test]
fn registered_raster_uses_row_major_palette_entries_and_preserves_packed_pixels() {
    let mut s = Session::try_new().expect("initialize session");
    s.eval_script(r#"
plot.new()
palette(c("red","blue"))
rs <- function(x) .External.graphics(graphics:::C_raster,x,0,0,1,1,0,TRUE)
invisible(rs(matrix(c(1,2,0,1),2)))
invisible(rs(structure(matrix(c(-1L,1L),1),class="nativeRaster")))
stopifnot(identical(tryCatch(rs(matrix(-1,1)),error=conditionMessage),"numerical color values must be >= 0, found -1"))
"#).unwrap();
    let images = s
        .heap
        .graphics
        .scene()
        .operations()
        .iter()
        .filter_map(|op| match op {
            DrawOperation::DrawImage { image, .. } => Some(image.pixels()),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(images.len(), 2);
    assert_eq!(
        images[0],
        &[
            255, 0, 0, 255, 0, 0, 255, 255, 255, 255, 255, 0, 255, 0, 0, 255
        ]
    );
    assert_eq!(images[1], &[255, 255, 255, 255, 1, 0, 0, 0]);
}
