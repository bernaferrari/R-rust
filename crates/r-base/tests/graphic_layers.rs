#![forbid(unsafe_code)]
use r_base::session::Session;
use r_graphics_engine::{Color, DrawOperation, PathCommand};

#[test]
fn registered_clip_erase_and_compound_paths() {
    let mut s = Session::try_new().expect("initialize session");
    s.eval_script(r#"
msg <- function(expr) tryCatch({force(expr);"success"},error=conditionMessage)
stopifnot(identical(msg(polypath(0:1,0:1)), "plot.new has not been called yet"))
plot.new()
plot.window(0:1,0:1)
clip(.9,.1,.2,.8)
stopifnot(identical(msg(clip(NA,1,0,1)),"invalid 'x1' argument"),
          identical(msg(clip(0,Inf,0,1)),"invalid 'x2' argument"),
          identical(msg(.External.graphics(graphics:::C_erase,"noColor")),"invalid color name 'noColor'"),
          identical(msg(polypath(c(1,Inf,2),1:3)),"invalid 'x' or 'y' (in 'GPath')"))
invisible(.External.graphics(graphics:::C_erase,"blue"))
polypath(c(0,1,1,NA,0,.5,.5),c(0,0,1,NA,1,1,.5),col={gc();"red"},border="blue")
"#).unwrap();
    let ops = s.heap.graphics.scene().operations();
    let [
        ..,
        DrawOperation::Clip(Some(rect)),
        DrawOperation::Path(erase),
        DrawOperation::Path(path),
    ] = ops
    else {
        panic!("unexpected layers {ops:?}")
    };
    let (left, top) = s.heap.graphics.user_to_device(0.1, 0.8);
    let (right, bottom) = s.heap.graphics.user_to_device(0.9, 0.2);
    assert_eq!(*rect, [left, top, right, bottom]);
    assert_eq!(erase.fill, Color::BLUE);
    assert_eq!(path.fill, Color::RED);
    assert_eq!(path.stroke.color, Color::BLUE);
    assert_eq!(path.commands.len(), 8);
    assert_eq!(path.commands[3], PathCommand::Close);
    assert_eq!(path.commands[7], PathCommand::Close);
    assert!(
        s.eval_script(".External.graphics(graphics:::C_path, 1,1, 2L,1L, 'blue', 'red', 1)")
            .is_err()
    );
}
