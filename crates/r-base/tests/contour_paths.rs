#![forbid(unsafe_code)]
use r_base::session::Session;
use r_graphics_engine::{DrawOperation, PathCommand};

#[test]
fn contour_lines_and_drawing_share_the_same_segments() {
    let mut session = Session::try_new().expect("initialize session");
    session.eval_script(r##"
z <- matrix(c(0,2),2,3)
count <- 0L
v <- contourLines(z, levels={gc(); count <<- count+1L; 1})
stopifnot(count == 1L, identical(v,list(list(level=1, x=c(.5,.5,.5), y=c(0,.5,1)))))
saddle <- contourLines(matrix(c(0,2,2,0),2), levels=1)
stopifnot(identical(saddle,list(list(level=1,x=c(.5,1),y=c(1,.5)),list(level=1,x=c(0,.5),y=c(.5,0)))))
triangle <- contourLines(matrix(c(0,NA,2,0),2), levels=1)
stopifnot(identical(triangle,list(list(level=1,x=c(0,.5),y=c(.5,1)))))
stopifnot(identical(contourLines(z,levels=numeric()),list()))
w <- NULL
ans <- withCallingHandlers(contourLines(matrix(1,2,2),levels=1),warning=function(e){
   w <<- conditionMessage(e)
   invokeRestart("muffleWarning")
})
stopifnot(is.null(ans), identical(w,"all z values are equal"))
stopifnot(is.null(contour(z,levels={gc();c(.5,1,1.5)},drawlabels=FALSE,
                           axes=FALSE,col=c("red","blue"),lwd=c(2,3))))
"##).unwrap();
    let graphics = &session.heap.graphics;
    let paths = graphics
        .scene()
        .operations()
        .iter()
        .filter_map(|op| match op {
            DrawOperation::Path(path) if path.commands.len() == 3 => Some(path),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(paths.len(), 3);
    for (i, path) in paths.iter().enumerate() {
        let x = (i + 1) as f64 / 4.;
        for (j, cmd) in path.commands.iter().enumerate() {
            let (dx, dy) = graphics.user_to_device(x, j as f64 / 2.);
            let expected = if j == 0 {
                PathCommand::MoveTo(dx, dy)
            } else {
                PathCommand::LineTo(dx, dy)
            };
            assert_eq!(*cmd, expected);
        }
    }
    assert_eq!(paths[0].stroke, paths[2].stroke);
    assert_ne!(paths[0].stroke, paths[1].stroke);
}

#[test]
fn contour_labels_draw_text_and_recycle() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r#"contour(matrix(c(0,2),2,5),levels=c(.5,1.5),
        labels="level", method="simple", axes=FALSE)"#,
        )
        .unwrap();
    let n = session
        .heap
        .graphics
        .scene()
        .operations()
        .iter()
        .filter(|op| matches!(op,DrawOperation::Text{text,..} if text.trim()=="level"))
        .count();
    assert_eq!(n, 2);
}

#[test]
fn contour_interpolation_and_truncation_warnings() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
z <- matrix(c(0,6),2,5)
v <- contourLines(c(4,9),1:5,z,levels=5)
stopifnot(all(sprintf("%a",v[[1]]$x)=="0x1.0555555555555p+3"))
options(max.contour.segments=2)
calls <- character()
v <- withCallingHandlers(contourLines(z,levels=1:2),warning=function(e){
  gc()
  calls <<- c(calls,as.character(conditionCall(e)[[1]]))
  invokeRestart("muffleWarning")
})
stopifnot(identical(calls,rep("contourLines",2)),identical(lengths(lapply(v,`[[`,"x")),c(3L,3L)))
"##,
        )
        .unwrap();
}
