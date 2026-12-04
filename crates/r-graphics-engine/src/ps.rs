//! PostScript serialization for recorded portable scenes.
//!
//! The writer follows GNU grDevices' Type-1 PostScript device contract: DSC
//! header, GNU's `.ps.prolog` operators, the standard font resources, y-up
//! device coordinates, rectangular clipping, state invalidation after clipping,
//! compact circle/rectangle operators, and horizontal justification through the
//! `t` operator.  Raster images remain outside this portable backend slice.

use crate::afm::{
    PostScriptFamily, encode_postscript_latin1, postscript_kern_positions,
    postscript_unkerned_width_units,
};
use crate::scene::{DrawOperation, Scene};
use crate::{Color, DashPattern, FontFace, LineCap, LineJoin, Path, PathCommand, Point, Stroke};
use std::io::{self, Write};

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

fn unsupported(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::Unsupported, message)
}

/// GNU PostScript colour models.  `SrgbPlusGray` is GNU's spelling
/// `srgb+gray`; `RgbNoGray` is `rgb-nogray`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PostScriptColorModel {
    Gray,
    Rgb,
    RgbNoGray,
    Srgb,
    SrgbPlusGray,
    Cmyk,
}

impl PostScriptColorModel {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "gray" | "grey" => Some(Self::Gray),
            "rgb" => Some(Self::Rgb),
            "rgb-nogray" => Some(Self::RgbNoGray),
            "srgb" => Some(Self::Srgb),
            "srgb+gray" => Some(Self::SrgbPlusGray),
            "cmyk" => Some(Self::Cmyk),
            _ => None,
        }
    }
}

/// Paper sizes admitted by GNU's PostScript device.  `default` resolves to
/// A4 in the portable runtime because the option-backed papersize lattice is
/// outside the device constructor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PostScriptPaper {
    A4,
    Letter,
    Legal,
    Executive,
    Special,
}

impl PostScriptPaper {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "default" | "Default" | "a4" | "A4" => Some(Self::A4),
            "letter" | "Letter" | "us" | "US" => Some(Self::Letter),
            "legal" | "Legal" => Some(Self::Legal),
            "executive" | "Executive" => Some(Self::Executive),
            "special" => Some(Self::Special),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::A4 => "a4",
            Self::Letter => "letter",
            Self::Legal => "legal",
            Self::Executive => "executive",
            Self::Special => "special",
        }
    }

    /// Unrotated paper dimensions in inches, exactly as devPS.c.
    pub fn dimensions_inches(self) -> (f64, f64) {
        match self {
            Self::A4 => (21.0 / 2.54, 29.7 / 2.54),
            Self::Letter => (8.5, 11.0),
            Self::Legal => (8.5, 14.0),
            Self::Executive => (7.25, 10.5),
            Self::Special => unreachable!("special paper follows the requested device size"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PostScriptOptions {
    pub family: PostScriptFamily,
    /// Additional admitted device families in constructor order.
    pub fonts: Vec<PostScriptFamily>,
    pub horizontal: bool,
    pub onefile: bool,
    pub paper: &'static str,
    pub title: String,
    /// Constructor background.  Alpha zero is transparent and emits nothing.
    pub bg: Color,
    pub colormodel: PostScriptColorModel,
    pub use_kerning: bool,
    pub fill_odd_even: bool,
    /// Unrotated paper dimensions in PostScript points.  Zero means the
    /// recorded page dimensions, which is exactly right for `paper="special"`.
    pub paper_width: f32,
    pub paper_height: f32,
    /// Device bounding box in PostScript coordinates.  `None` means the full
    /// recorded page, the common `paper="special"` arrangement.
    pub bounding_box: Option<[f32; 4]>,
    /// GNU clamps device fonts to the paper's larger dimension.  Zero uses
    /// the portable serializer's effectively unbounded default.
    pub max_point_size: i32,
    /// Exact device dimensions in points before scene raster-dimension
    /// rounding.  Zero falls back to the recorded scene dimensions.
    pub device_width: f32,
    pub device_height: f32,
}

impl Default for PostScriptOptions {
    fn default() -> Self {
        Self {
            family: PostScriptFamily::Helvetica,
            fonts: Vec::new(),
            horizontal: true,
            onefile: true,
            paper: "a4",
            title: "R Graphics Output".to_string(),
            bg: Color {
                r: 255,
                g: 255,
                b: 255,
                a: 0,
            },
            colormodel: PostScriptColorModel::Srgb,
            use_kerning: true,
            fill_odd_even: false,
            paper_width: 0.0,
            paper_height: 0.0,
            bounding_box: None,
            max_point_size: 0,
            device_width: 0.0,
            device_height: 0.0,
        }
    }
}

fn ps_bytes(bytes: &[u8]) -> String {
    let mut out = String::new();
    out.push('(');
    for byte in bytes.iter().copied() {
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
";

const SRGB_PROLOG: &str = "/sRGB { [ /CIEBasedABC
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
";

fn component(value: u8) -> String {
    if value == 0 {
        "0".to_string()
    } else if value == 255 {
        "1".to_string()
    } else {
        format!("{:.4}", f64::from(value) / 255.0)
    }
}

fn write_color_body(
    out: &mut impl Write,
    color: Color,
    model: PostScriptColorModel,
) -> io::Result<()> {
    let r = f64::from(color.r) / 255.0;
    let g = f64::from(color.g) / 255.0;
    let b = f64::from(color.b) / 255.0;
    if color.r == color.g
        && color.g == color.b
        && !matches!(
            model,
            PostScriptColorModel::Cmyk
                | PostScriptColorModel::Srgb
                | PostScriptColorModel::RgbNoGray
        )
    {
        write!(out, "{} setgray", component(color.r))?;
        return Ok(());
    }
    match model {
        PostScriptColorModel::Gray => {
            write!(out, "{:.4} setgray", 0.213 * r + 0.715 * g + 0.072 * b)?;
        }
        PostScriptColorModel::Cmyk => {
            let mut c = 1.0 - r;
            let mut m = 1.0 - g;
            let mut y = 1.0 - b;
            let k = c.min(m).min(y);
            if k == 1.0 {
                c = 0.0;
                m = 0.0;
                y = 0.0;
            } else {
                c = (c - k) / (1.0 - k);
                m = (m - k) / (1.0 - k);
                y = (y - k) / (1.0 - k);
            }
            // GNU's PostScriptSetCol includes the newline in the cmyk branch
            // itself; preserving that rather odd byte shape is intentional.
            writeln!(
                out,
                "{} {} {} {} setcmykcolor",
                cmyk_component(c),
                cmyk_component(m),
                cmyk_component(y),
                cmyk_component(k)
            )?;
        }
        PostScriptColorModel::Rgb
        | PostScriptColorModel::RgbNoGray
        | PostScriptColorModel::Srgb
        | PostScriptColorModel::SrgbPlusGray => {
            let operator = if matches!(
                model,
                PostScriptColorModel::Srgb | PostScriptColorModel::SrgbPlusGray
            ) {
                "srgb"
            } else {
                "rgb"
            };
            write!(
                out,
                "{} {} {} {}",
                component(color.r),
                component(color.g),
                component(color.b),
                operator
            )?;
        }
    }
    Ok(())
}

fn cmyk_component(value: f64) -> String {
    if value == 0.0 {
        "0".to_string()
    } else if value == 1.0 {
        "1".to_string()
    } else {
        format!("{value:.4}")
    }
}

fn ordered_families(options: &PostScriptOptions) -> Vec<PostScriptFamily> {
    let mut families = vec![options.family];
    for family in options.fonts.iter().copied() {
        if !families.contains(&family) {
            families.push(family);
        }
    }
    families
}

fn write_needed_resources(out: &mut impl Write, families: &[PostScriptFamily]) -> io::Result<()> {
    let mut first = true;
    for family in families {
        for face in [
            FontFace::Plain,
            FontFace::Bold,
            FontFace::Italic,
            FontFace::BoldItalic,
        ] {
            let name = family.postscript_font_name(face);
            if first {
                writeln!(out, "%%DocumentNeededResources: font {name}")?;
                first = false;
            } else {
                writeln!(out, "%%+ font {name}")?;
            }
        }
        writeln!(out, "%%+ font Symbol")?;
    }
    Ok(())
}

fn write_font_resources(out: &mut impl Write, families: &[PostScriptFamily]) -> io::Result<()> {
    for (family_index, family) in families.iter().enumerate() {
        let base = family_index * 5;
        for (face_offset, face) in [
            FontFace::Plain,
            FontFace::Bold,
            FontFace::Italic,
            FontFace::BoldItalic,
        ]
        .into_iter()
        .enumerate()
        {
            let index = base + face_offset + 1;
            let name = family.postscript_font_name(face);
            writeln!(out, "%%IncludeResource: font {name}")?;
            writeln!(out, "/{name} findfont")?;
            writeln!(out, "dup length dict begin")?;
            writeln!(
                out,
                "  {{1 index /FID ne {{def}} {{pop pop}} ifelse}} forall"
            )?;
            writeln!(out, "  /Encoding ISOLatin1Encoding def")?;
            writeln!(out, "  currentdict")?;
            writeln!(out, "  end")?;
            writeln!(out, "/Font{index} exch definefont pop")?;
        }
        let index = base + 5;
        writeln!(out, "%%IncludeResource: font Symbol")?;
        writeln!(out, "/Symbol findfont")?;
        writeln!(out, "dup length dict begin")?;
        writeln!(
            out,
            "  {{1 index /FID ne {{def}} {{pop pop}} ifelse}} forall"
        )?;
        writeln!(out, "  currentdict")?;
        writeln!(out, "  end")?;
        writeln!(out, "/Font{index} exch definefont pop")?;
    }
    Ok(())
}

#[derive(Debug, PartialEq)]
struct LineTextureKey {
    width: f32,
    intervals: Vec<f32>,
}

#[derive(Debug, Default)]
struct EmissionState {
    color: Option<Color>,
    fill: Option<Color>,
    font: Option<(usize, i32)>,
    texture: Option<LineTextureKey>,
    cap: Option<LineCap>,
    join: Option<LineJoin>,
    mitre: Option<f32>,
}

impl EmissionState {
    fn invalidate(&mut self) {
        *self = Self::default();
    }
}

fn logical_dash_intervals(stroke: &Stroke) -> Vec<f32> {
    match &stroke.dash_pattern {
        Some(DashPattern { intervals, .. }) => {
            // The portable drawing layer stores dash lengths in device units,
            // already multiplied by lwd.  GNU's PostScript device instead keeps
            // the original lty nibbles and performs cap adjustment at emission
            // time, so recover those dimensionless lengths here.
            if stroke.width != 0.0 {
                intervals.iter().map(|value| value / stroke.width).collect()
            } else {
                intervals.clone()
            }
        }
        None => Vec::new(),
    }
}

fn write_color(
    out: &mut impl Write,
    state: &mut EmissionState,
    color: Color,
    model: PostScriptColorModel,
) -> io::Result<()> {
    if state.color != Some(color) {
        write_color_body(out, color, model)?;
        writeln!(out)?;
        state.color = Some(color);
    }
    Ok(())
}

fn write_fill(
    out: &mut impl Write,
    state: &mut EmissionState,
    color: Color,
    model: PostScriptColorModel,
) -> io::Result<()> {
    if state.fill != Some(color) {
        write!(out, "/bg {{ ")?;
        write_color_body(out, color, model)?;
        writeln!(out, " }} def")?;
        state.fill = Some(color);
    }
    Ok(())
}

fn write_line_state(
    out: &mut impl Write,
    state: &mut EmissionState,
    stroke: &Stroke,
) -> io::Result<()> {
    let texture = LineTextureKey {
        width: stroke.width,
        intervals: logical_dash_intervals(stroke),
    };
    if state.texture.as_ref() != Some(&texture) {
        let mut linewidth = f64::from(stroke.width) * 0.75;
        if linewidth < 0.01 {
            linewidth = 0.01;
        }
        writeln!(out, "{linewidth:.2} setlinewidth")?;

        let adjustment = if stroke.cap == LineCap::Butt {
            0.0
        } else {
            1.0
        };
        let mut values = Vec::with_capacity(texture.intervals.len());
        let mut allzero = true;
        for (index, logical) in texture.intervals.iter().copied().enumerate() {
            let adjusted = if index % 2 == 1 {
                logical + adjustment
            } else if texture.intervals.len() == 1 && logical == 1.0 {
                1.0
            } else {
                logical - adjustment
            };
            let mut dash = linewidth * f64::from(adjusted.max(0.0));
            if dash < 0.0 {
                dash = 0.0;
            }
            if dash > 0.01 {
                allzero = false;
            }
            values.push(dash);
        }
        write!(out, "[")?;
        if !allzero {
            for value in values {
                write!(out, " {value:.2}")?;
            }
        }
        writeln!(out, "] 0 setdash")?;
        state.texture = Some(texture);
    }
    if state.cap != Some(stroke.cap) {
        writeln!(
            out,
            "{} setlinecap",
            match stroke.cap {
                LineCap::Round => 1,
                LineCap::Butt => 0,
                LineCap::Square => 2,
            }
        )?;
        state.cap = Some(stroke.cap);
    }
    if state.join != Some(stroke.join) {
        writeln!(
            out,
            "{} setlinejoin",
            match stroke.join {
                LineJoin::Round => 1,
                LineJoin::Miter => 0,
                LineJoin::Bevel => 2,
            }
        )?;
        state.join = Some(stroke.join);
    }
    if state.mitre != Some(stroke.miter_limit) {
        writeln!(out, "{:.2} setmiterlimit", stroke.miter_limit)?;
        state.mitre = Some(stroke.miter_limit);
    }
    Ok(())
}

fn write_font_state(
    out: &mut impl Write,
    state: &mut EmissionState,
    face: usize,
    size: f32,
    max_point_size: i32,
) -> io::Result<i32> {
    let mut rounded = (f64::from(size) + 0.5).floor() as i32;
    if rounded < 1 || (max_point_size > 0 && rounded > max_point_size) {
        rounded = 10;
    }
    if state.font != Some((face, rounded)) {
        writeln!(out, "/Font{face} findfont {rounded} s")?;
        state.font = Some((face, rounded));
    }
    Ok(rounded)
}

// Rmath's fround(x, 2) uses decimal round-to-even after scaling.  The inputs
// here are ordinary page coordinates, well below the no-rounding magnitude
// cutoff, so the central branch of nmath/fround.c is the complete lattice.
fn fround2(value: f64) -> f64 {
    if !value.is_finite() || value == 0.0 {
        return value;
    }
    let sign = if value < 0.0 { -1.0 } else { 1.0 };
    let x = value.abs();
    let x10 = x * 100.0;
    let i10 = x10.floor();
    let down = i10 / 100.0;
    let up = x10.ceil() / 100.0;
    let du = up - x;
    let dd = x - down;
    sign * if du < dd || ((i10 % 2.0) == 1.0 && du == dd) {
        up
    } else {
        down
    }
}

fn write_rline_to(out: &mut impl Write, x0: f64, y0: f64, x1: f64, y1: f64) -> io::Result<()> {
    let x = fround2(x1) - fround2(x0);
    let y = fround2(y1) - fround2(y0);
    if x.abs() < 0.005 {
        write!(out, "0")?;
    } else {
        write!(out, "{x:.2}")?;
    }
    if y.abs() < 0.005 {
        write!(out, " 0")?;
    } else {
        write!(out, " {y:.2}")?;
    }
    writeln!(out, " l")
}

fn approx_eq(a: f32, b: f32) -> bool {
    (a - b).abs() <= 0.000_1
}

fn rectangle_geometry(path: &Path, height: f32) -> Option<(f64, f64, f64, f64)> {
    let [
        PathCommand::MoveTo(x, y),
        PathCommand::LineTo(x2, y2),
        PathCommand::LineTo(x3, y3),
        PathCommand::LineTo(x4, y4),
        PathCommand::Close,
    ] = path.commands.as_slice()
    else {
        return None;
    };
    if !approx_eq(*y, *y2) || !approx_eq(*x2, *x3) || !approx_eq(*y3, *y4) || !approx_eq(*x4, *x) {
        return None;
    }
    let width = x2 - x;
    let height_down = y3 - y2;
    if width <= 0.0 || height_down <= 0.0 {
        return None;
    }
    // Scene rectangles are y-down; GNU's r operator receives the lower-left
    // corner and positive extents in y-up device coordinates.
    Some((
        f64::from(*x),
        f64::from(height - (*y + height_down)),
        f64::from(width),
        f64::from(height_down),
    ))
}

fn circle_geometry(path: &Path, height: f32) -> Option<(f64, f64, f64)> {
    let [
        PathCommand::MoveTo(x0, y0),
        PathCommand::CubicTo(_, _, _, _, xend, _),
        ..,
        PathCommand::Close,
    ] = path.commands.as_slice()
    else {
        return None;
    };
    let cx = *xend;
    let cy = *y0;
    let radius = x0 - cx;
    if radius <= 0.0 {
        return None;
    }
    // Path::circle is the only portable Bézier circle producer.  Rebuilding
    // the radius from f32 endpoints can lose one ulp, so compare shape with
    // a tight coordinate tolerance rather than accepting arbitrary curves.
    let expected = Path::circle(cx, cy, radius).commands;
    if expected.len() != path.commands.len()
        || !expected.iter().zip(&path.commands).all(|(want, got)| {
            use PathCommand as P;
            match (want, got) {
                (P::MoveTo(a, b), P::MoveTo(c, d)) | (P::LineTo(a, b), P::LineTo(c, d)) => {
                    approx_eq(*a, *c) && approx_eq(*b, *d)
                }
                (P::CubicTo(a1, b1, a2, b2, a3, b3), P::CubicTo(c1, d1, c2, d2, c3, d3)) => {
                    approx_eq(*a1, *c1)
                        && approx_eq(*b1, *d1)
                        && approx_eq(*a2, *c2)
                        && approx_eq(*b2, *d2)
                        && approx_eq(*a3, *c3)
                        && approx_eq(*b3, *d3)
                }
                (P::Close, P::Close) => true,
                _ => false,
            }
        })
    {
        return None;
    }
    Some((f64::from(cx), f64::from(height - cy), f64::from(radius)))
}

fn write_generic_geometry(
    out: &mut impl Write,
    path: &Path,
    height: f32,
    polygon: bool,
) -> io::Result<()> {
    writeln!(out, "np")?;
    let mut current = (0.0f64, 0.0f64);
    let mut first_move = true;
    let mut vertex_index = 0usize;
    let close_count = path
        .commands
        .iter()
        .filter(|command| matches!(command, PathCommand::Close))
        .count();
    let mut closes_seen = 0usize;
    for command in &path.commands {
        match *command {
            PathCommand::MoveTo(x, y) => {
                current = (f64::from(x), f64::from(height - y));
                if polygon || !first_move {
                    writeln!(out, " {:.2} {:.2} m", current.0, current.1)?;
                } else {
                    writeln!(out, "{:.2} {:.2} m", current.0, current.1)?;
                }
                first_move = false;
            }
            PathCommand::LineTo(x, y) => {
                let next = (f64::from(x), f64::from(height - y));
                vertex_index += 1;
                if vertex_index.is_multiple_of(100) {
                    writeln!(out, "{:.2} {:.2} lineto", next.0, next.1)?;
                } else {
                    write_rline_to(out, current.0, current.1, next.0, next.1)?;
                }
                current = next;
            }
            PathCommand::QuadTo(cx, cy, x, y) => {
                // PostScript has only cubics.  Promote the quadratic exactly.
                let (x0, y0) = current;
                let c1x = x0 + 2.0 / 3.0 * (f64::from(cx) - x0);
                let c1y = y0 + 2.0 / 3.0 * (f64::from(height - cy) - y0);
                let endx = f64::from(x);
                let endy = f64::from(height - y);
                let c2x = endx + 2.0 / 3.0 * (f64::from(cx) - endx);
                let c2y = endy + 2.0 / 3.0 * (f64::from(height - cy) - endy);
                writeln!(
                    out,
                    "{:.2} {:.2} {:.2} {:.2} {:.2} {:.2} curveto",
                    c1x, c1y, c2x, c2y, endx, endy
                )?;
                current = (endx, endy);
            }
            PathCommand::CubicTo(c1x, c1y, c2x, c2y, x, y) => {
                let endx = f64::from(x);
                let endy = f64::from(height - y);
                writeln!(
                    out,
                    "{:.2} {:.2} {:.2} {:.2} {:.2} {:.2} curveto",
                    f64::from(c1x),
                    f64::from(height - c1y),
                    f64::from(c2x),
                    f64::from(height - c2y),
                    endx,
                    endy
                )?;
                current = (endx, endy);
            }
            PathCommand::ArcTo { x, y, .. } => {
                let next = (f64::from(x), f64::from(height - y));
                vertex_index += 1;
                write_rline_to(out, current.0, current.1, next.0, next.1)?;
                current = next;
            }
            PathCommand::Close => {
                closes_seen += 1;
                if closes_seen < close_count {
                    writeln!(out, "cp")?;
                }
            }
        }
    }
    Ok(())
}

fn write_path(
    out: &mut impl Write,
    state: &mut EmissionState,
    path: &Path,
    height: f32,
    model: PostScriptColorModel,
    fill_odd_even: bool,
) -> io::Result<()> {
    // R_OPAQUE is exactly alpha==255.  Semi-transparent paint is warned about
    // and skipped by GNU's Level-2 PostScript device rather than flattened.
    let fill = path.fill.a == 255;
    let stroke = path.stroke.color.a == 255;
    if !fill && !stroke {
        return Ok(());
    }
    let mut code = if fill { 2 } else { 0 } + if stroke { 1 } else { 0 };
    if fill && fill_odd_even {
        code |= 4;
    }
    if fill {
        write_fill(out, state, path.fill, model)?;
    }
    if stroke {
        write_color(out, state, path.stroke.color, model)?;
        write_line_state(out, state, &path.stroke)?;
    }
    if let Some((x, y, width, rect_height)) = rectangle_geometry(path, height) {
        writeln!(out, "{x:.2} {y:.2} {width:.2} {rect_height:.2} r p{code}")?;
        return Ok(());
    }
    if let Some((x, y, radius)) = circle_geometry(path, height) {
        writeln!(out, "{x:.2} {y:.2} {radius:.2} c p{code}")?;
        return Ok(());
    }
    let polygon = fill
        || path
            .commands
            .iter()
            .any(|command| matches!(command, PathCommand::Close));
    write_generic_geometry(out, path, height, polygon)?;
    if polygon {
        writeln!(out, "cp p{code}")?;
    } else {
        writeln!(out, "o")?;
    }
    Ok(())
}

fn write_clip(
    out: &mut impl Write,
    state: &mut EmissionState,
    clip: Option<[f32; 4]>,
    width: f32,
    height: f32,
) -> io::Result<()> {
    let [left, top, right, bottom] = clip.unwrap_or([0.0, 0.0, width, height]);
    writeln!(
        out,
        "{:.2} {:.2} {:.2} {:.2} cl",
        f64::from(left),
        f64::from(height - bottom),
        f64::from(right),
        f64::from(height - top)
    )?;
    // GNU's cl operator is grestore/gsave based, so every monitored graphics
    // state value becomes unknown and must be restated on next use.
    state.invalidate();
    Ok(())
}

#[derive(Clone, Copy)]
struct TextEmissionContext<'a> {
    height: f32,
    model: PostScriptColorModel,
    max_point_size: i32,
    families: &'a [PostScriptFamily],
    use_kerning: bool,
}

fn write_text(
    out: &mut impl Write,
    state: &mut EmissionState,
    text: &str,
    position: Point,
    params: &crate::PlotParameters,
    context: TextEmissionContext<'_>,
) -> io::Result<()> {
    if params.text_color.a != 255 || text.is_empty() {
        return Ok(());
    }
    let text_family = params.font_family.unwrap_or(context.families[0]);
    let family_index = context
        .families
        .iter()
        .position(|family| *family == text_family)
        .map(|index| index + 1)
        .unwrap_or(1);
    let style = match params.font_face {
        FontFace::Plain => 1,
        FontFace::Bold => 2,
        FontFace::Italic => 3,
        FontFace::BoldItalic => 4,
    };
    let face = (family_index - 1) * 5 + style;
    let rounded_size =
        write_font_state(out, state, face, params.font_size, context.max_point_size)?;
    write_color(out, state, params.text_color, context.model)?;
    let hadj_value = f64::from(params.text_anchor.fraction());
    let hadj = if hadj_value == 0.0 {
        "0".to_string()
    } else if hadj_value == 0.5 {
        ".5".to_string()
    } else if hadj_value == 1.0 {
        "1".to_string()
    } else {
        format!("{hadj_value:.2}")
    };
    let rot = params.text_angle;
    let rot_text = if rot == 0.0 {
        "0".to_string()
    } else if rot == 90.0 {
        "90".to_string()
    } else {
        format!("{rot:.2}")
    };
    let x0 = f64::from(position.x);
    let y0 = f64::from(context.height - position.y);
    let encoded = encode_postscript_latin1(text);
    let kern_positions = if context.use_kerning {
        postscript_kern_positions(text, text_family, params.font_face)
    } else {
        Vec::new()
    };
    if kern_positions.is_empty() {
        return writeln!(
            out,
            "{x0:.2} {y0:.2} {} {hadj} {rot_text} t",
            ps_bytes(&encoded)
        );
    }

    // PostScriptTextKern cannot delegate justification to `t`: the operator's
    // stringwidth does not know where the segmented kern adjustments will be.
    // GNU therefore left-adjusts manually using the *unkerned* width sum and
    // emits ta/tb pieces inside one rotated graphics-state scope.
    let angle = f64::from(rot).to_radians();
    let width_units = f64::from(postscript_unkerned_width_units(
        text,
        text_family,
        params.font_face,
    ));
    let width = 0.001 * f64::from(rounded_size) * width_units;
    let mut xcur = x0 - hadj_value * width * angle.cos();
    let mut ycur = y0 - hadj_value * width * angle.sin();
    let mut nout = 0usize;
    let mut relative = false;
    for (index, kern) in kern_positions {
        let end = index + 1;
        if relative {
            write!(out, "\n{xcur:.3} {} tb", ps_bytes(&encoded[nout..end]))?;
        } else {
            write!(
                out,
                "{xcur:.2} {ycur:.2} {} {rot_text} ta",
                ps_bytes(&encoded[nout..end])
            )?;
        }
        nout = end;
        xcur = 0.001 * f64::from(rounded_size) * f64::from(kern);
        ycur = 0.0;
        relative = true;
    }
    if relative {
        write!(out, "\n{xcur:.3} {} tb", ps_bytes(&encoded[nout..]))?;
    } else {
        write!(
            out,
            "{xcur:.2} {ycur:.2} {} {rot_text} ta",
            ps_bytes(&encoded[nout..])
        )?;
    }
    writeln!(out, " gr")
}

/// Serialize recorded pages as one PostScript document.
fn write_image(
    out: &mut impl Write,
    image: &crate::RasterImage,
    transform: [f64; 6],
    interpolate: bool,
    page_height: f32,
    model: PostScriptColorModel,
) -> io::Result<()> {
    let iw = image.width() as usize;
    let ih = image.height() as usize;
    let [a, b, c, d, e, f] = transform;
    let xlen = (a * a + b * b).sqrt();
    let ylen = (c * c + d * d).sqrt();
    if xlen == 0.0 || ylen == 0.0 {
        return Ok(());
    }
    let width = xlen * iw as f64;
    let height = ylen * ih as f64;
    let angle = (-b).atan2(a).to_degrees();
    let tx = e + c * ih as f64;
    let ty = f64::from(page_height) - (f + d * ih as f64);
    writeln!(out, "gsave")?;
    match model {
        PostScriptColorModel::Srgb => {}
        PostScriptColorModel::SrgbPlusGray => writeln!(out, "sRGB")?,
        PostScriptColorModel::Gray => writeln!(out, "/DeviceGray setcolorspace")?,
        _ => writeln!(out, "/DeviceRGB setcolorspace")?,
    }
    writeln!(out, "{tx:.2} {ty:.2} translate")?;
    if angle != 0.0 {
        writeln!(out, "{angle:.2} rotate")?;
    }
    writeln!(out, "{width:.2} {height:.2} scale")?;
    let (ow, oh) = if interpolate {
        ((width as usize).max(1), (height as usize).max(1))
    } else {
        (iw, ih)
    };
    writeln!(out, "8 dict dup begin")?;
    writeln!(out, "  /ImageType 1 def")?;
    writeln!(out, "  /Width {ow} def")?;
    writeln!(out, "  /Height {oh} def")?;
    writeln!(out, "  /BitsPerComponent 8 def")?;
    writeln!(
        out,
        "  /Decode {} def",
        if model == PostScriptColorModel::Gray {
            "[0 1]"
        } else {
            "[0 1 0 1 0 1]"
        }
    )?;
    writeln!(out, "  /DataSource currentfile /ASCIIHexDecode filter def")?;
    writeln!(out, "  /ImageMatrix [{ow} 0 0 -{oh} 0 {oh}] def")?;
    writeln!(out, "end")?;
    writeln!(out, "image")?;
    let pixels = image.pixels();
    let sample = |x: usize, y: usize| -> (u8, u8, u8) {
        if !interpolate {
            let base = (y * iw + x) * 4;
            return (pixels[base], pixels[base + 1], pixels[base + 2]);
        }
        // GNU engine.c's fixed-point bilinear interpolator: source positions
        // in sixteenths, half-pixel origin offset, and edge replication.
        let scx = 16.0 * iw as f64 / ow as f64;
        let scy = 16.0 * ih as f64 / oh as f64;
        let xpm = (scx * x as f64 - 8.0).max(0.0) as usize;
        let ypm = (scy * y as f64 - 8.0).max(0.0) as usize;
        let xp = xpm >> 4;
        let yp = ypm >> 4;
        let xf = (xpm & 15) as u32;
        let yf = (ypm & 15) as u32;
        let at = |xx: usize, yy: usize| {
            let base = (yy.min(ih - 1) * iw + xx.min(iw - 1)) * 4;
            (pixels[base], pixels[base + 1], pixels[base + 2])
        };
        let p1 = at(xp, yp);
        let (p2, p3, p4) = if xp > iw.saturating_sub(2) || yp > ih.saturating_sub(2) {
            if yp > ih.saturating_sub(2) && xp <= iw.saturating_sub(2) {
                let p2 = at(xp + 1, yp);
                (p2, p1, p2)
            } else if xp > iw.saturating_sub(2) && yp <= ih.saturating_sub(2) {
                let p3 = at(xp, yp + 1);
                (p1, p3, p3)
            } else {
                (p1, p1, p1)
            }
        } else {
            (at(xp + 1, yp), at(xp, yp + 1), at(xp + 1, yp + 1))
        };
        let area00 = (16 - xf) * (16 - yf);
        let area10 = xf * (16 - yf);
        let area01 = (16 - xf) * yf;
        let area11 = xf * yf;
        let channel = |index: usize| {
            let select = |pixel: (u8, u8, u8)| match index {
                0 => u32::from(pixel.0),
                1 => u32::from(pixel.1),
                _ => u32::from(pixel.2),
            };
            ((area00 * select(p1)
                + area10 * select(p2)
                + area01 * select(p3)
                + area11 * select(p4)
                + 128)
                >> 8) as u8
        };
        (channel(0), channel(1), channel(2))
    };
    for y in 0..oh {
        for x in 0..ow {
            let (r, g, b) = sample(x, y);
            if model == PostScriptColorModel::Gray {
                let gray =
                    (0.213 * f64::from(r) + 0.715 * f64::from(g) + 0.072 * f64::from(b) + 0.49)
                        as u8;
                write!(out, "{gray:02x}")?;
            } else {
                write!(out, "{r:02x}{g:02x}{b:02x}")?;
            }
        }
    }
    writeln!(out, ">")?;
    writeln!(out, "grestore")?;
    Ok(())
}

pub fn write_postscript(pages: &[Scene], options: PostScriptOptions) -> io::Result<Vec<u8>> {
    if pages.is_empty() {
        return Err(invalid("PostScript output requires at least one page"));
    }
    let (width_u, height_u) = pages[0].dimensions();
    if width_u == 0 || height_u == 0 {
        return Err(invalid("PostScript pages must have nonzero dimensions"));
    }
    let width = if options.device_width > 0.0 {
        options.device_width
    } else {
        width_u as f32
    };
    let height = if options.device_height > 0.0 {
        options.device_height
    } else {
        height_u as f32
    };
    let paper_width = if options.paper_width > 0.0 {
        options.paper_width
    } else {
        width
    };
    let paper_height = if options.paper_height > 0.0 {
        options.paper_height
    } else {
        height
    };
    let bounding_box = options.bounding_box.unwrap_or([0.0, 0.0, width, height]);
    let mut out = Vec::new();
    if options.onefile {
        writeln!(out, "%!PS-Adobe-3.0")?;
    } else {
        writeln!(out, "%!PS-Adobe-3.0 EPSF-3.0")?;
    }
    let families = ordered_families(&options);
    write_needed_resources(&mut out, &families)?;
    if options.onefile {
        writeln!(
            out,
            "%%DocumentMedia: {} {:.0} {:.0} 0 () ()",
            options.paper, paper_width, paper_height
        )?;
    }
    writeln!(out, "%%Title: {}", options.title)?;
    writeln!(out, "%%Creator: R Software")?;
    writeln!(out, "%%Pages: (atend)")?;
    if options.onefile && options.paper != "special" {
        writeln!(
            out,
            "%%Orientation: {}",
            if options.horizontal {
                "Landscape"
            } else {
                "Portrait"
            }
        )?;
    }
    writeln!(
        out,
        "%%BoundingBox: {:.0} {:.0} {:.0} {:.0}",
        bounding_box[0], bounding_box[1], bounding_box[2], bounding_box[3]
    )?;
    writeln!(out, "%%EndComments")?;
    writeln!(out, "%%BeginProlog")?;
    write!(out, "/bp  {{ gs")?;
    if options.colormodel == PostScriptColorModel::Srgb {
        write!(out, " sRGB")?;
    }
    if options.horizontal {
        write!(out, " {paper_width:.2} 0 translate 90 rotate")?;
    }
    writeln!(out, " gs }} def")?;
    out.write_all(PROLOG.as_bytes())?;
    if matches!(
        options.colormodel,
        PostScriptColorModel::Srgb | PostScriptColorModel::SrgbPlusGray
    ) {
        out.write_all(SRGB_PROLOG.as_bytes())?;
        if options.colormodel == PostScriptColorModel::SrgbPlusGray {
            writeln!(out, "/srgb {{ sRGB setcolor }} bind def")?;
        } else {
            writeln!(out, "/srgb {{ setcolor }} bind def")?;
        }
    }
    write_font_resources(&mut out, &families)?;
    writeln!(out, "%%EndProlog")?;

    let mut state = EmissionState::default();
    for (index, page) in pages.iter().enumerate() {
        page.validate().map_err(invalid)?;
        if page.dimensions() != (width_u, height_u) {
            return Err(unsupported("PostScript pages must share dimensions"));
        }
        writeln!(out, "%%Page: {} {}", index + 1, index + 1)?;
        writeln!(out, "bp")?;
        state.invalidate();
        if options.bg.a != 0 {
            write_fill(&mut out, &mut state, options.bg, options.colormodel)?;
            writeln!(
                out,
                "0.00 0.00 {:.2} {:.2} r p2",
                f64::from(width),
                f64::from(height)
            )?;
        }
        let text_context = TextEmissionContext {
            height,
            model: options.colormodel,
            max_point_size: options.max_point_size,
            families: &families,
            use_kerning: options.use_kerning,
        };
        for operation in page.operations() {
            match operation {
                DrawOperation::Clear(_) => {}
                DrawOperation::Clip(rect) => {
                    write_clip(&mut out, &mut state, *rect, width, height)?;
                }
                DrawOperation::Path(path) => write_path(
                    &mut out,
                    &mut state,
                    path,
                    height,
                    options.colormodel,
                    options.fill_odd_even,
                )?,
                DrawOperation::Text {
                    text,
                    position,
                    params,
                } => write_text(&mut out, &mut state, text, *position, params, text_context)?,
                DrawOperation::DrawImage {
                    image,
                    transform,
                    interpolate,
                } => write_image(
                    &mut out,
                    image,
                    *transform,
                    *interpolate,
                    height,
                    options.colormodel,
                )?,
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
            commands: vec![
                PathCommand::MoveTo(84.8, 155.73),
                PathCommand::LineTo(147.2, 154.14),
            ],
            stroke: Stroke::new(1.0, Color::BLACK),
            ..Default::default()
        }));
        scene.push(DrawOperation::Text {
            text: "hello".into(),
            position: Point {
                x: 158.4,
                y: 105.02,
            },
            params: PlotParameters {
                font_size: 12.0,
                text_color: Color::BLACK,
                ..Default::default()
            },
        });
        let bytes = write_postscript(
            &[scene],
            PostScriptOptions {
                horizontal: false,
                onefile: false,
                paper: "special",
                ..Default::default()
            },
        )
        .unwrap();
        let text = String::from_utf8(bytes).unwrap();
        assert!(text.contains("%!PS-Adobe-3.0 EPSF-3.0"));
        assert!(
            text.contains("%%DocumentNeededResources: font Helvetica\n%%+ font Helvetica-Bold")
        );
        assert!(text.contains("%%Title: R Graphics Output\n%%Creator: R Software"));
        assert!(!text.contains("%%Orientation: Portrait"));
        assert!(text.contains("59.04 73.44 257.76 156.96 cl"));
        assert!(text.contains("84.80 60.27 m"));
        assert!(text.contains("62.40 1.59 l"));
        assert!(text.contains("/Font1 findfont 12 s"));
        assert!(text.contains("(hello) 0 0 t"));
        assert!(text.ends_with("%%EOF\n"));
    }

    #[test]
    fn suppresses_state_repeated_across_primitives() {
        let mut scene = Scene::new(100, 100);
        let stroke = Stroke::new(1.0, Color::RED);
        for x in [10.0, 20.0] {
            scene.push(DrawOperation::Path(crate::Path {
                commands: vec![
                    PathCommand::MoveTo(x, 10.0),
                    PathCommand::LineTo(x + 5.0, 20.0),
                ],
                stroke: stroke.clone(),
                ..Default::default()
            }));
        }
        let bytes = write_postscript(
            &[scene],
            PostScriptOptions {
                horizontal: false,
                onefile: false,
                paper: "special",
                ..Default::default()
            },
        )
        .unwrap();
        let text = String::from_utf8(bytes).unwrap();
        assert_eq!(text.matches("1 0 0 srgb").count(), 1);
        assert_eq!(text.matches("0.75 setlinewidth").count(), 1);
    }

    #[test]
    fn detects_compact_rectangle_and_circle_geometry() {
        let mut scene = Scene::new(100, 100);
        let mut rect = crate::Path::rect(10.0, 20.0, 30.0, 40.0);
        rect.fill = Color::BLUE;
        rect.stroke = Stroke::new(1.0, Color::RED);
        scene.push(DrawOperation::Path(rect));
        let mut circle = crate::Path::circle(50.0, 50.0, 5.0);
        circle.fill = Color::BLUE;
        scene.push(DrawOperation::Path(circle));
        let bytes = write_postscript(
            &[scene],
            PostScriptOptions {
                horizontal: false,
                onefile: false,
                paper: "special",
                ..Default::default()
            },
        )
        .unwrap();
        let text = String::from_utf8(bytes).unwrap();
        assert!(text.contains("10.00 40.00 30.00 40.00 r p3"));
        assert!(text.contains("50.00 50.00 5.00 c p2"));
    }
}
