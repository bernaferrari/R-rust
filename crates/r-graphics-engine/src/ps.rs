//! PostScript serialization for recorded portable scenes.
//!
//! The writer follows GNU grDevices' Type-1 PostScript device contract: DSC
//! header, GNU's `.ps.prolog` operators, the five standard font resources,
//! y-up device coordinates, rectangular clipping, stroked/filled paths, and
//! horizontal justification through the `t` operator.  Raster images remain
//! outside this first portable backend slice.

use crate::afm::PostScriptFamily;
use crate::scene::{DrawOperation, Scene};
use crate::{Color, DashPattern, FontFace, LineCap, LineJoin, Path, PathCommand, Stroke, TextAnchor};
use std::io::{self, Write};

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

fn unsupported(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::Unsupported, message)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PostScriptOptions {
    pub family: PostScriptFamily,
    pub horizontal: bool,
    pub onefile: bool,
    pub paper: &'static str,
}

impl Default for PostScriptOptions {
    fn default() -> Self {
        Self {
            family: PostScriptFamily::Helvetica,
            horizontal: true,
            onefile: true,
            paper: "a4",
        }
    }
}

struct Number(f32);

impl std::fmt::Display for Number {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut value = self.0;
        if value.abs() < 0.000_000_1 {
            value = 0.0;
        }
        write!(f, "{value:.2}")
    }
}

fn trim_number(value: f32) -> String {
    if value.fract().abs() < 1e-6 {
        format!("{}", value.round() as i32)
    } else {
        format!("{value:.2}")
    }
}

fn color_numbers(color: Color) -> String {
    fn channel(value: u8) -> String {
        if value == 0 {
            "0".to_string()
        } else if value == 255 {
            "1".to_string()
        } else {
            format!("{:.3}", f64::from(value) / 255.0)
        }
    }
    format!("{} {} {}", channel(color.r), channel(color.g), channel(color.b))
}

fn ps_string(text: &str) -> String {
    let mut out = String::new();
    out.push('(');
    for byte in text.bytes() {
        match byte {
            b'(' | b')' | b'\\' => {
                out.push('\\');
                out.push(byte as char);
            }
            0x20..=0x7e | 0xa0..=0xff => out.push(byte as char),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            _ => out.push_str(&format!("\\{:03o}", byte)),
        }
    }
    out.push(')');
    out
}

const PROLOG: &str = "% begin .ps.prolog
/gs  { gsave } bind def
/gr  { grestore } bind def
/ep  { showpage gr gr } bind def
/m   { moveto } bind def
/l  { rlineto } bind def
/np  { newpath } bind def
/cp  { closepath } bind def
/f   { fill } bind def
/o   { stroke } bind def
/c   { newpath 0 360 arc } bind def
/r   { 4 2 roll moveto 1 copy 3 -1 roll exch 0 exch rlineto 0 rlineto -1 mul 0 exch rlineto closepath } bind def
/p1  { stroke } bind def
/p2  { gsave bg fill grestore newpath } bind def
/p3  { gsave bg fill grestore stroke } bind def
/p6  { gsave bg eofill grestore newpath } bind def
/p7  { gsave bg eofill grestore stroke } bind def
/t   { 5 -2 roll moveto gsave rotate
       1 index stringwidth pop
       mul neg 0 rmoveto show grestore } bind def
/ta  { 4 -2 roll moveto gsave rotate show } bind def
/tb  { 2 -1 roll 0 rmoveto show } bind def
/cl  { grestore gsave newpath 3 index 3 index moveto 1 index
       4 -1 roll lineto  exch 1 index lineto lineto
       closepath clip newpath } bind def
/rgb { setrgbcolor } bind def
/s   { scalefont setfont } bind def
% end   .ps.prolog
/sRGB { [ /CIEBasedABC
          << /DecodeLMN
               [ { dup 0.03928 le
                        {12.92321 div}
                        {0.055 add 1.055 div 2.4 exp }
                     ifelse
                 } bind dup dup
               ]
             /MatrixLMN [0.412457 0.212673 0.019334
                         0.357576 0.715152 0.119192
                         0.180437 0.072175 0.950301]
             /WhitePoint [0.9505 1.0 1.0890]
           >>
         ] setcolorspace } bind def
/srgb { setcolor } bind def
";

fn write_font_resources(out: &mut impl Write, family: PostScriptFamily) -> io::Result<()> {
    for face in [
        FontFace::Plain,
        FontFace::Bold,
        FontFace::Italic,
        FontFace::BoldItalic,
    ]
    .into_iter()
    .enumerate()
    {
        let (index, face) = (face.0 + 1, face.1);
        let name = family.postscript_font_name(face);
        writeln!(out, "%%IncludeResource: font {name}")?;
        writeln!(out, "/{name} findfont")?;
        writeln!(out, "dup length dict begin")?;
        writeln!(out, "  {{1 index /FID ne {{def}} {{pop pop}} ifelse}} forall")?;
        writeln!(out, "  /Encoding ISOLatin1Encoding def")?;
        writeln!(out, "  currentdict")?;
        writeln!(out, "  end")?;
        writeln!(out, "/Font{index} exch definefont pop")?;
    }
    writeln!(out, "%%IncludeResource: font Symbol")?;
    writeln!(out, "/Symbol findfont")?;
    writeln!(out, "dup length dict begin")?;
    writeln!(out, "  {{1 index /FID ne {{def}} {{pop pop}} ifelse}} forall")?;
    writeln!(out, "  currentdict")?;
    writeln!(out, "  end")?;
    writeln!(out, "/Font5 exch definefont pop")?;
    Ok(())
}

fn write_color(out: &mut impl Write, color: Color) -> io::Result<()> {
    writeln!(out, "{} srgb", color_numbers(color))
}

fn write_line_state(out: &mut impl Write, stroke: &Stroke) -> io::Result<()> {
    // GNU stores lwd=1 as 0.75 PostScript points on a 72dpi device.
    writeln!(out, "{:.2} setlinewidth", stroke.width.max(0.0) * 0.75)?;
    match &stroke.dash_pattern {
        Some(DashPattern { intervals, offset }) if !intervals.is_empty() => {
            write!(out, "[")?;
            for value in intervals {
                write!(out, " {}", Number(*value * 0.75))?;
            }
            writeln!(out, "] {} setdash", Number(*offset * 0.75))?;
        }
        _ => writeln!(out, "[] 0 setdash")?,
    }
    writeln!(
        out,
        "{} setlinecap",
        match stroke.cap {
            LineCap::Butt => 1,
            LineCap::Round => 1,
            LineCap::Square => 2,
        }
    )?;
    writeln!(
        out,
        "{} setlinejoin",
        match stroke.join {
            LineJoin::Miter => 1,
            LineJoin::Round => 1,
            LineJoin::Bevel => 2,
        }
    )?;
    writeln!(out, "{:.2} setmiterlimit", stroke.miter_limit.max(10.0))
}

fn write_path_geometry(
    out: &mut impl Write,
    path: &Path,
    height: f32,
) -> io::Result<()> {
    writeln!(out, "np")?;
    let mut current = (0.0f32, 0.0f32);
    for command in &path.commands {
        match *command {
            PathCommand::MoveTo(x, y) => {
                current = (x, y);
                writeln!(out, "{} {} m", Number(x), Number(height - y))?;
            }
            PathCommand::LineTo(x, y) => {
                let dx = x - current.0;
                let dy = (height - y) - (height - current.1);
                current = (x, y);
                writeln!(out, "{} {} l", Number(dx), Number(dy))?;
            }
            PathCommand::QuadTo(cx, cy, x, y) => {
                // PostScript has only cubics.  Promote the quadratic exactly.
                let (x0, y0) = current;
                let c1x = x0 + 2.0 / 3.0 * (cx - x0);
                let c1y = y0 + 2.0 / 3.0 * (cy - y0);
                let c2x = x + 2.0 / 3.0 * (cx - x);
                let c2y = y + 2.0 / 3.0 * (cy - y);
                writeln!(
                    out,
                    "{} {} {} {} {} {} curveto",
                    Number(c1x),
                    Number(height - c1y),
                    Number(c2x),
                    Number(height - c2y),
                    Number(x),
                    Number(height - y)
                )?;
                current = (x, y);
            }
            PathCommand::CubicTo(c1x, c1y, c2x, c2y, x, y) => {
                writeln!(
                    out,
                    "{} {} {} {} {} {} curveto",
                    Number(c1x),
                    Number(height - c1y),
                    Number(c2x),
                    Number(height - c2y),
                    Number(x),
                    Number(height - y)
                )?;
                current = (x, y);
            }
            PathCommand::ArcTo { x, y, .. } => {
                let dx = x - current.0;
                let dy = (height - y) - (height - current.1);
                current = (x, y);
                writeln!(out, "{} {} l", Number(dx), Number(dy))?;
            }
            PathCommand::Close => writeln!(out, "cp")?,
        }
    }
    Ok(())
}

fn write_path(out: &mut impl Write, path: &Path, height: f32) -> io::Result<()> {
    let fill = path.fill.a != 0;
    let stroke = path.stroke.width > 0.0 && path.stroke.color.a != 0;
    if !fill && !stroke {
        return Ok(());
    }
    write_line_state(out, &path.stroke)?;
    if fill {
        writeln!(out, "/bg {{ {} srgb }} def", color_numbers(path.fill))?;
    }
    if stroke {
        write_color(out, path.stroke.color)?;
    }
    write_path_geometry(out, path, height)?;
    writeln!(out, "{}", if fill && stroke { "p3" } else if fill { "p2" } else { "p1" })
}

fn write_clip(out: &mut impl Write, clip: Option<[f32; 4]>, width: f32, height: f32) -> io::Result<()> {
    let [left, top, right, bottom] = clip.unwrap_or([0.0, 0.0, width, height]);
    // Scene rectangles are y-down [left, top, right, bottom]; GNU's `cl`
    // operator takes x0 y0 x1 y1 in y-up coordinates.
    writeln!(
        out,
        "{} {} {} {} cl",
        Number(left),
        Number(height - bottom),
        Number(right),
        Number(height - top)
    )
}

fn write_text(
    out: &mut impl Write,
    text: &str,
    x: f32,
    y: f32,
    params: &crate::PlotParameters,
    height: f32,
) -> io::Result<()> {
    if params.text_color.a == 0 || text.is_empty() {
        return Ok(());
    }
    let face = match params.font_face {
        FontFace::Plain => 1,
        FontFace::Bold => 2,
        FontFace::Italic => 3,
        FontFace::BoldItalic => 4,
    };
    writeln!(out, "/Font{face} findfont {} s", trim_number(params.font_size))?;
    write_color(out, params.text_color)?;
    let hadj = match params.text_anchor {
        TextAnchor::Start => "0",
        TextAnchor::Middle => ".5",
        TextAnchor::End => "1",
    };
    writeln!(
        out,
        "{} {} {} {} {} t",
        Number(x),
        Number(height - y),
        ps_string(text),
        hadj,
        trim_number(params.text_angle)
    )
}

/// Serialize recorded pages as one PostScript document.
pub fn write_postscript(pages: &[Scene], options: PostScriptOptions) -> io::Result<Vec<u8>> {
    if pages.is_empty() {
        return Err(invalid("PostScript output requires at least one page"));
    }
    let (width_u, height_u) = pages[0].dimensions();
    if width_u == 0 || height_u == 0 {
        return Err(invalid("PostScript pages must have nonzero dimensions"));
    }
    let width = width_u as f32;
    let height = height_u as f32;
    let mut out = Vec::new();
    if options.onefile {
        writeln!(out, "%!PS-Adobe-3.0")?;
        if options.paper == "special" {
            writeln!(out, "%%DocumentMedia: special {} {} 0 () ()", width_u, height_u)?;
        } else {
            writeln!(out, "%%DocumentMedia: {} {} {} 0 () ()", options.paper, width_u, height_u)?;
        }
    } else {
        writeln!(out, "%!PS-Adobe-3.0 EPSF-3.0")?;
    }
    writeln!(out, "%%Orientation: {}", if options.horizontal { "Landscape" } else { "Portrait" })?;
    writeln!(out, "%%Pages: (atend)")?;
    writeln!(out, "%%BoundingBox: 0 0 {} {}", width_u, height_u)?;
    writeln!(out, "%%EndComments")?;
    writeln!(out, "%%BeginProlog")?;
    if options.horizontal {
        writeln!(out, "/bp  {{ gs sRGB {:.2} 0 translate 90 rotate gs }} def", width)?;
    } else {
        writeln!(out, "/bp  {{ gs sRGB gs }} def")?;
    }
    out.write_all(PROLOG.as_bytes())?;
    write_font_resources(&mut out, options.family)?;
    writeln!(out, "%%EndProlog")?;

    for (index, page) in pages.iter().enumerate() {
        page.validate().map_err(invalid)?;
        if page.dimensions() != (width_u, height_u) {
            return Err(unsupported("PostScript pages must share dimensions"));
        }
        writeln!(out, "%%Page: {} {}", index + 1, index + 1)?;
        writeln!(out, "bp")?;
        for operation in page.operations() {
            match operation {
                DrawOperation::Clear(_) => {}
                DrawOperation::Clip(rect) => {
                    write_clip(&mut out, *rect, width, height)?;
                }
                DrawOperation::Path(path) => write_path(&mut out, path, height)?,
                DrawOperation::Text { text, position, params } => {
                    write_text(&mut out, text, position.x, position.y, params, height)?
                }
                DrawOperation::DrawImage { .. } => {
                    return Err(unsupported("PostScript raster images are not supported"));
                }
            }
        }
        writeln!(out, "ep")?;
    }
    writeln!(out, "%%Trailer")?;
    writeln!(out, "%%Pages: {}", pages.len())?;
    writeln!(out, "%%EOF")?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DrawTarget, PathCommand, PlotParameters, Point};

    #[test]
    fn serializes_header_clip_line_and_text() {
        let mut scene = Scene::new(288, 216);
        scene.push(DrawOperation::Clear(Color::WHITE));
        scene.set_clip(Some([59.04, 59.04, 257.76, 142.56]));
        scene.push(DrawOperation::Path(crate::Path {
            commands: vec![PathCommand::MoveTo(84.8, 155.73), PathCommand::LineTo(147.2, 154.14)],
            stroke: Stroke::new(1.0, Color::BLACK),
            ..Default::default()
        }));
        scene.push(DrawOperation::Text {
            text: "hello".into(),
            position: Point { x: 158.4, y: 105.02 },
            params: PlotParameters { font_size: 12.0, text_color: Color::BLACK, ..Default::default() },
        });
        let bytes = write_postscript(&[scene], PostScriptOptions { horizontal: false, onefile: false, paper: "special", ..Default::default() }).unwrap();
        let text = String::from_utf8(bytes).unwrap();
        assert!(text.contains("%!PS-Adobe-3.0 EPSF-3.0"));
        assert!(text.contains("59.04 73.44 257.76 156.96 cl"));
        assert!(text.contains("84.80 60.27 m"));
        assert!(text.contains("62.40 1.59 l"));
        assert!(text.contains("/Font1 findfont 12 s"));
        assert!(text.contains("(hello) 0 0 t"));
        assert!(text.ends_with("%%EOF\n"));
    }
}
