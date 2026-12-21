use r_graphics_engine::{Color, DrawOperation};
use r_runtime::embed::PureSession;

#[test]
fn matplot_uses_gnu_column_styles_and_matrix_recycling() {
    let mut session = PureSession::try_new().expect("initialize session");
    let scene = session.record_scene(r#"
stopifnot(is.function(graphics::matplot), !is.primitive(graphics::matplot))
par(mar=rep(0,4))
matplot(1:4,cbind(1:4,4:1,c(1,3,2,4)),type="l",lty=c(1,2),lwd=c(1,4,2),col=c("red","blue"),axes=FALSE,ann=FALSE)
"#,480,360).unwrap();
    let lines: Vec<_> = scene
        .operations()
        .iter()
        .filter_map(|op| match op {
            DrawOperation::Path(p)
                if p.stroke.color == Color::RED || p.stroke.color == Color::BLUE =>
            {
                Some((
                    p.stroke.color,
                    p.stroke.width,
                    p.stroke.dash_pattern.is_some(),
                ))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        lines,
        vec![
            (Color::RED, 1., false),
            (Color::BLUE, 4., true),
            (Color::RED, 2., false)
        ]
    );
}
