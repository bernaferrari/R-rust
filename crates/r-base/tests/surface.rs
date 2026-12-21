#![forbid(unsafe_code)]
use r_base::session::Session;
use r_graphics_engine::{Color, DrawOperation, PathCommand};

#[test]
fn registered_grids_and_xy_add_colored_paths_to_the_existing_window() {
    let mut s = Session::try_new().expect("initialize session");
    s.eval_script(
        r#"
plot.new()
plot.window(c(0,2),c(0,1))
n <- 0L
z <- matrix(c(0,2,0,2),2)
stopifnot(is.null(.filled.contour(0:1,0:1,z,0:2,{gc();n <<- n + 1L; c("red","blue")})),n == 1L)
stopifnot(is.null(.External.graphics(graphics:::C_image,0:2,0:1,c(0L,1L),c("blue","red"))))
stopifnot(is.null(plot.xy(list(x=c(.1,.9),y=c(.2,.8)),"l", col="blue")))
stopifnot(is.null(plot.xy(list(x=c(.1,.9),y=c(.2,.8)),"p", col="red",pch=16)))
"#,
    )
    .unwrap();
    let graphics = &s.heap.graphics;
    let paths = graphics
        .scene()
        .operations()
        .iter()
        .filter_map(|op| match op {
            DrawOperation::Path(path) => Some(path),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(paths.len(), 7);
    let (xm, ym) = graphics.user_to_device(0.5, 0.);
    assert_eq!(paths[0].commands[1], PathCommand::LineTo(xm, ym));
    assert_eq!(paths[1].commands[0], PathCommand::MoveTo(xm, ym));
    for (path, color) in paths
        .iter()
        .zip([Color::RED, Color::BLUE, Color::BLUE, Color::RED])
    {
        assert_eq!(path.fill, color);
        assert_eq!(path.stroke.color.a, 0);
        assert_eq!(path.commands.last(), Some(&PathCommand::Close));
    }
    assert_eq!(paths[4].stroke.color, Color::BLUE);
    assert_eq!(paths[4].commands.len(), 2);
    assert_eq!(paths[5].fill, Color::RED);
    assert_eq!(paths[6].fill, Color::RED);
}

#[test]
fn registered_grid_errors_precede_any_geometry() {
    let mut s = Session::try_new().expect("initialize session");
    s.eval_script(r#"
fc <- function(x=0:1,y=0:1,z=matrix(c(0,2,0,2),2),levels=0:2,col=c("red","blue")) .External.graphics(graphics:::C_filledcontour,x,y,z,levels,col)
xy <- function(z=list(c(0,1),c(0,1)),type="l") .External.graphics(graphics:::C_plotXY,z,type,1L,1L,"red",NA,1,1)
msg <- function(expr) tryCatch({force(expr);"unexpected success"},error=conditionMessage)
stopifnot(identical(msg(fc()),"plot.new has not been called yet"),
          identical(msg(xy()),"plot.new has not been called yet"))
plot.new()
plot.window(c(0,2),c(0,1))
stopifnot(identical(msg(fc(x=0)),"insufficient 'x' or 'y' values"),
          identical(msg(fc(z=1:4)),"dimension mismatch"),
          identical(msg(fc(z=matrix(1:6,2))),"dimension mismatch"),
          identical(msg(fc(x=c(1,1))),"invalid x / y values or limits"),
          identical(msg(fc(y=c(0,NA))),"invalid x / y values or limits"),
          identical(msg(fc(levels=numeric())),"no contour values"),
          identical(msg(fc(levels=c(0,Inf))),"invalid contour levels: must be strictly increasing"),
          identical(msg(fc(levels=c(1,1))),"invalid contour levels: must be strictly increasing"),
          identical(msg(fc(col="noColour")),"invalid color name 'noColour'"),
          identical(msg(xy(z=list(1:2,1:2))),"invalid type passed to graphics function"),
          identical(msg(xy(z=1:4)),"invalid plotting structure"),
          identical(msg(xy(z=list(c(1),c(0,1)))),"'x' and 'y' lengths differ in plot.xy()"),
          identical(msg(xy(type="q")),"invalid plot type 'q'"),
          identical(msg(.External.graphics(graphics:::C_persp,1)),"too few parameters"))
style <- function(pch=1L,lty=1L,col="blue",bg=NA) .External.graphics(graphics:::C_plotXY,list(.2,.1),"p",pch,lty,col,bg,1,1)
stopifnot(identical(msg(style(col=c("blue","badColor"))),"invalid color name 'badColor'"),
          identical(msg(style(bg="badColor")),"invalid color name 'badColor'"),
          identical(msg(style(lty="bad")),"invalid line type: must be length 2, 4, 6 or 8"),
          identical(msg(style(pch=c(NA,TRUE))),"only NA allowed in logical plotting symbol"))
# The stock image wrapper guards its native pointer lengths. A direct call also
# needs a checked product before accessing cells in the portable renderer.
stopifnot(identical(msg(.External.graphics(graphics:::C_image,0:2,0:2,0L,"red")),"dimension mismatch"))
"#).unwrap();
    assert!(
        !s.heap
            .graphics
            .scene()
            .operations()
            .iter()
            .any(|op| matches!(op, DrawOperation::Path(_)))
    );
}
#[test]
fn perspective_checks_and_projects_the_original_grid() {
    let mut s = Session::try_new().expect("initialize session");
    s.eval_script(
        r#"
p <- function(x=0:1,y=0:1,z=matrix(1:4,2),...) persp(x,y,z,box=FALSE,axes=FALSE,...)
msg <- function(expr) tryCatch({force(expr);"unexpected success"},error=conditionMessage)
stopifnot(identical(msg(p(x=1)),"invalid 'x' argument"),
          identical(msg(p(y=1)),"invalid 'y' argument"),
          identical(msg(p(z=matrix(1:6,2))),"invalid 'z' argument"),
          identical(msg(p(xlim=1)),"invalid 'xlim' argument"),
          identical(msg(p(z=matrix(1,2,2))),"invalid 'z' limits"),
          identical(msg(p(ylim=c(1,0))),"invalid 'y' limits"),
          identical(msg(p(theta=NA_real_)),"invalid viewing parameters"),
          identical(msg(p(r=-2)),"invalid viewing parameters"),
          identical(msg(p(expand=-2)),"invalid 'expand' value"),
          identical(msg(p(nticks=-1)),"invalid 'nticks' value"),
          identical(msg(p(ticktype="no")),"invalid 'ticktype' value"),
          identical(msg(p(col="noColour")),"invalid color name 'noColour'"))
m <- p(col={gc(); "red"}, border="blue")
stopifnot(identical(dim(m),c(4L,4L)),
          isTRUE(all.equal(m[,1],c(2,0,0,-1))),
          abs(m[4,4]-3.19749006)<1e-8)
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
    assert_eq!(paths[0].fill, Color::RED);
    assert_eq!(paths[0].stroke.color, Color::BLUE);
    assert_eq!(paths[0].commands.len(), 5);
    assert_eq!(paths[0].commands.last(), Some(&PathCommand::Close));
}
