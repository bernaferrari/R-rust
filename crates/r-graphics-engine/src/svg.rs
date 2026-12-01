//! SVG serialization of recorded scenes — the vector document mirror of
//! the PDF writer, one scene unit equal to one user unit exactly as the
//! device's 72dpi geometry pins.

use crate::{DrawOperation, PathCommand, Scene};

/// Serialize the scene to SVG — paths become path elements, text
/// anchored at position, clears as the background rect. Device
/// coordinates are y-down in SVG exactly as the scene records them.
pub fn scene_to_svg(scene: &Scene) -> String {
    let (w, h) = scene.dimensions();
    let mut out = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}\" height=\"{}\" viewBox=\"0 0 {} {}\">\n",
        w, h, w, h
    );
    let color_hex = |c: &crate::Color| format!("#{:02X}{:02X}{:02X}", c.r, c.g, c.b);
    for op in scene.operations() {
        match op {
            DrawOperation::Clear(c) => {
                out.push_str(&format!(
                    "<rect x=\"0\" y=\"0\" width=\"{}\" height=\"{}\" fill=\"{}\"/>\n",
                    w,
                    h,
                    color_hex(c)
                ));
            }
            DrawOperation::Path(path) => {
                let mut d = String::new();
                for cmd in &path.commands {
                    match cmd {
                        PathCommand::MoveTo(x, y) => d.push_str(&format!("M {:.2} {:.2} ", x, y)),
                        PathCommand::LineTo(x, y) => d.push_str(&format!("L {:.2} {:.2} ", x, y)),
                        PathCommand::QuadTo(cx, cy, x, y) => {
                            d.push_str(&format!("Q {:.2} {:.2} {:.2} {:.2} ", cx, cy, x, y))
                        }
                        PathCommand::CubicTo(c1x, c1y, c2x, c2y, x, y) => d.push_str(&format!(
                            "C {:.2} {:.2} {:.2} {:.2} {:.2} {:.2} ",
                            c1x, c1y, c2x, c2y, x, y
                        )),
                        PathCommand::ArcTo { x, y, .. } => {
                            d.push_str(&format!("L {:.2} {:.2} ", x, y))
                        }
                        PathCommand::Close => d.push('Z'),
                    }
                }
                let fill = if path.fill.a == 0 {
                    "none".to_string()
                } else {
                    color_hex(&path.fill)
                };
                let dash = path
                    .stroke
                    .dash_pattern
                    .as_ref()
                    .map(|dash| {
                        let intervals = dash
                            .intervals
                            .iter()
                            .map(|interval| format!("{:.2}", interval))
                            .collect::<Vec<_>>()
                            .join(",");
                        format!(
                            " stroke-dasharray=\"{}\" stroke-dashoffset=\"{:.2}\"",
                            intervals, dash.offset
                        )
                    })
                    .unwrap_or_default();
                out.push_str(&format!(
                    "<path d=\"{}\" fill=\"{}\" stroke=\"{}\" stroke-width=\"{:.2}\"{}/>\n",
                    d.trim(),
                    fill,
                    color_hex(&path.stroke.color),
                    path.stroke.width,
                    dash
                ));
            }
            DrawOperation::Text { text, position, .. } => {
                let escaped = text
                    .replace('&', "&amp;")
                    .replace('<', "&lt;")
                    .replace('>', "&gt;");
                out.push_str(&format!(
                    "<text x=\"{:.2}\" y=\"{:.2}\" font-size=\"12\" fill=\"black\">{}</text>\n",
                    position.x, position.y, escaped
                ));
            }
            _ => {}
        }
    }
    out.push_str("</svg>\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Color, Path, PlotParameters, Point, Stroke};

    #[test]
    fn clear_and_path_serialize_as_vector_elements() {
        let mut scene = Scene::new(100, 80);
        scene.push(DrawOperation::Clear(Color::WHITE));
        scene.push(DrawOperation::Path(
            Path::rect(10.0, 10.0, 50.0, 30.0)
                .with_fill(Color::BLUE)
                .with_stroke(Stroke::new(2.0, Color::BLACK)),
        ));
        let svg = scene_to_svg(&scene);
        assert!(svg.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<svg"));
        assert!(svg.contains("width=\"100\" height=\"80\""));
        assert!(
            svg.contains("<rect x=\"0\" y=\"0\" width=\"100\" height=\"80\" fill=\"#FFFFFF\"/>")
        );
        assert!(svg.contains("fill=\"#0000FF\""));
        assert!(svg.contains("stroke=\"#000000\" stroke-width=\"2.00\""));
        assert!(svg.ends_with("</svg>\n"));
    }

    #[test]
    fn text_escapes_markup_significant_characters() {
        let mut scene = Scene::new(100, 80);
        scene.push(DrawOperation::Text {
            text: "a<b>&c".to_string(),
            position: Point { x: 5.0, y: 20.0 },
            params: PlotParameters::default(),
        });
        let svg = scene_to_svg(&scene);
        assert!(svg.contains("a&lt;b&gt;&amp;c"));
    }
}
