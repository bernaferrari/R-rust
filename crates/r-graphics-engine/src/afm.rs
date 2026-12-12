//! Adobe Font Metrics for the standard PostScript font families.
//!
//! GNU R's PostScript and PDF devices read the AFM tables shipped in
//! `grDevices/afm` at device-open time.  The portable runtime has no R_HOME
//! layout to discover, so the fourteen standard font metric files and the
//! Latin-1 encoding vector are embedded here and parsed once.  The parser is
//! deliberately small but follows devPS.c's relevant contract: reencode the
//! Type 1 fonts through the device encoding vector, retain glyph bounding
//! boxes, and apply pairwise kerning when the device enables it.

use crate::{FontFace, TextMetrics};
use std::collections::BTreeMap;
use std::sync::OnceLock;

const NA_SHORT: i16 = -30000;

#[derive(Debug, Clone, Copy)]
struct GlyphMetrics {
    width: i16,
    bbox: [i16; 4],
}

impl Default for GlyphMetrics {
    fn default() -> Self {
        Self {
            width: NA_SHORT,
            bbox: [0; 4],
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct KernPair {
    first: u8,
    second: u8,
    kern: i16,
}

#[derive(Debug)]
pub struct AfmFont {
    font_name: String,
    glyphs: Box<[GlyphMetrics; 256]>,
    kern_pairs: Vec<KernPair>,
}

impl AfmFont {
    pub fn font_name(&self) -> &str {
        &self.font_name
    }

    fn glyph(&self, byte: u8) -> GlyphMetrics {
        self.glyphs[byte as usize]
    }

    /// Width in em units of one already device-encoded byte string.
    fn encoded_width(&self, bytes: &[u8], use_kerning: bool) -> i64 {
        let mut sum = 0i64;
        for (index, &byte) in bytes.iter().enumerate() {
            let width = self.glyph(byte).width;
            if width != NA_SHORT {
                sum += i64::from(width);
            }
            if use_kerning && index + 1 < bytes.len() {
                let next = bytes[index + 1];
                if let Some(pair) = self
                    .kern_pairs
                    .iter()
                    .find(|pair| pair.first == byte && pair.second == next)
                {
                    sum += i64::from(pair.kern);
                }
            }
        }
        sum
    }

    /// Width of one input line in typographic points at `size`.
    pub fn line_width_points(&self, line: &str, size: f32, use_kerning: bool) -> f32 {
        size * self.encoded_width(&encode_latin1(line), use_kerning) as f32 / 1000.0
    }

    /// Width of the whole string in points, using GNU's widest-line rule.
    pub fn width_points(&self, text: &str, size: f32, use_kerning: bool) -> f32 {
        text.split('\n')
            .map(|line| self.line_width_points(line, size, use_kerning))
            .fold(0.0, f32::max)
    }

    /// Height inputs used by GEStrHeight: the ascent of literal `M`, plus
    /// the corresponding descent (zero for the standard fonts' capital M).
    pub fn capital_m_points(&self, size: f32) -> (f32, f32) {
        let glyph = self.glyph(b'M');
        (
            size * f32::from(glyph.bbox[3]) / 1000.0,
            size * f32::from(-glyph.bbox[1]) / 1000.0,
        )
    }

    /// Per-string ink extents used by GEText's exact vertical centering.
    /// GNU scans every device-encoded glyph and takes the maximum ascender
    /// and maximum positive depth.  Unlike a typographic line box, the first
    /// glyph establishes both values even when its depth is negative.
    pub fn vertical_extents_points(&self, line: &str, size: f32) -> (f32, f32) {
        let mut ascent: Option<f32> = None;
        let mut depth: Option<f32> = None;
        for byte in encode_latin1(line) {
            let glyph = self.glyph(byte);
            let asc = size * f32::from(glyph.bbox[3]) / 1000.0;
            let dep = size * f32::from(-glyph.bbox[1]) / 1000.0;
            ascent = Some(ascent.map_or(asc, |best| best.max(asc)));
            depth = Some(depth.map_or(dep, |best| best.max(dep)));
        }
        (ascent.unwrap_or(0.0), depth.unwrap_or(0.0))
    }
}

/// The Type 1 families whose metrics make up the standard PostScript 14.
/// `Symbol` is also the fifth face of each Type 1 family in GNU's device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum PostScriptFamily {
    Helvetica,
    Times,
    Courier,
    Symbol,
    ZapfDingbats,
}

impl PostScriptFamily {
    /// Resolve the user-visible family spellings admitted by the portable
    /// base-device lattice.  `sans`, `serif`, and `mono` are GNU's standard
    /// aliases; the empty family is the device default, which the caller maps
    /// before admission (the file devices default to Helvetica).
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "" | "sans" | "Helvetica" => Some(Self::Helvetica),
            "serif" | "Times" => Some(Self::Times),
            "mono" | "Courier" => Some(Self::Courier),
            "symbol" | "Symbol" => Some(Self::Symbol),
            "ZapfDingbats" => Some(Self::ZapfDingbats),
            _ => None,
        }
    }

    fn face_font(self, face: FontFace) -> &'static AfmFont {
        if self == Self::Symbol {
            return symbol_font();
        }
        if self == Self::ZapfDingbats {
            return zapf_dingbats_font();
        }
        match (self, face) {
            (Self::Helvetica, FontFace::Plain) => helvetica_font(FontFace::Plain),
            (Self::Helvetica, FontFace::Bold) => helvetica_font(FontFace::Bold),
            (Self::Helvetica, FontFace::Italic) => helvetica_font(FontFace::Italic),
            (Self::Helvetica, FontFace::BoldItalic) => helvetica_font(FontFace::BoldItalic),
            (Self::Times, FontFace::Plain) => times_font(FontFace::Plain),
            (Self::Times, FontFace::Bold) => times_font(FontFace::Bold),
            (Self::Times, FontFace::Italic) => times_font(FontFace::Italic),
            (Self::Times, FontFace::BoldItalic) => times_font(FontFace::BoldItalic),
            (Self::Courier, FontFace::Plain) => courier_font(FontFace::Plain),
            (Self::Courier, FontFace::Bold) => courier_font(FontFace::Bold),
            (Self::Courier, FontFace::Italic) => courier_font(FontFace::Italic),
            (Self::Courier, FontFace::BoldItalic) => courier_font(FontFace::BoldItalic),
            (Self::Symbol, _) | (Self::ZapfDingbats, _) => unreachable!(),
        }
    }

    /// Font name used in PostScript resource emission for one logical face.
    pub fn postscript_font_name(self, face: FontFace) -> &'static str {
        match (self, face) {
            (Self::Helvetica, FontFace::Plain) => "Helvetica",
            (Self::Helvetica, FontFace::Bold) => "Helvetica-Bold",
            (Self::Helvetica, FontFace::Italic) => "Helvetica-Oblique",
            (Self::Helvetica, FontFace::BoldItalic) => "Helvetica-BoldOblique",
            (Self::Times, FontFace::Plain) => "Times-Roman",
            (Self::Times, FontFace::Bold) => "Times-Bold",
            (Self::Times, FontFace::Italic) => "Times-Italic",
            (Self::Times, FontFace::BoldItalic) => "Times-BoldItalic",
            (Self::Courier, FontFace::Plain) => "Courier",
            (Self::Courier, FontFace::Bold) => "Courier-Bold",
            (Self::Courier, FontFace::Italic) => "Courier-Oblique",
            (Self::Courier, FontFace::BoldItalic) => "Courier-BoldOblique",
            (Self::Symbol, _) => "Symbol",
            (Self::ZapfDingbats, _) => "ZapfDingbats",
        }
    }
}

fn font_face_index(face: FontFace) -> usize {
    match face {
        FontFace::Plain => 0,
        FontFace::Bold => 1,
        FontFace::Italic => 2,
        FontFace::BoldItalic => 3,
    }
}

fn helvetica_font(face: FontFace) -> &'static AfmFont {
    static FONTS: [OnceLock<AfmFont>; 4] = [
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
    ];
    const DATA: [&str; 4] = [
        include_str!("../assets/afm/Helvetica.afm"),
        include_str!("../assets/afm/Helvetica-Bold.afm"),
        include_str!("../assets/afm/Helvetica-Oblique.afm"),
        include_str!("../assets/afm/Helvetica-BoldOblique.afm"),
    ];
    FONTS[font_face_index(face)].get_or_init(|| parse_afm(DATA[font_face_index(face)], true))
}

fn times_font(face: FontFace) -> &'static AfmFont {
    static FONTS: [OnceLock<AfmFont>; 4] = [
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
    ];
    const DATA: [&str; 4] = [
        include_str!("../assets/afm/Times-Roman.afm"),
        include_str!("../assets/afm/Times-Bold.afm"),
        include_str!("../assets/afm/Times-Italic.afm"),
        include_str!("../assets/afm/Times-BoldItalic.afm"),
    ];
    FONTS[font_face_index(face)].get_or_init(|| parse_afm(DATA[font_face_index(face)], true))
}

fn courier_font(face: FontFace) -> &'static AfmFont {
    static FONTS: [OnceLock<AfmFont>; 4] = [
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
    ];
    const DATA: [&str; 4] = [
        include_str!("../assets/afm/Courier.afm"),
        include_str!("../assets/afm/Courier-Bold.afm"),
        include_str!("../assets/afm/Courier-Oblique.afm"),
        include_str!("../assets/afm/Courier-BoldOblique.afm"),
    ];
    FONTS[font_face_index(face)].get_or_init(|| parse_afm(DATA[font_face_index(face)], true))
}

fn symbol_font() -> &'static AfmFont {
    static FONT: OnceLock<AfmFont> = OnceLock::new();
    FONT.get_or_init(|| parse_afm(include_str!("../assets/afm/Symbol.afm"), false))
}

fn zapf_dingbats_font() -> &'static AfmFont {
    static FONT: OnceLock<AfmFont> = OnceLock::new();
    FONT.get_or_init(|| parse_afm(include_str!("../assets/afm/ZapfDingbats.afm"), false))
}

/// R's public numeric queries retain double precision. Raster text uses
/// TextMetrics (f32) only at the draw boundary.
pub fn postscript_dimensions(
    text: &str,
    family: PostScriptFamily,
    face: FontFace,
    size: f64,
    use_kerning: bool,
) -> (f64, f64) {
    let font = family.face_font(face);
    let width = text
        .split('\n')
        .map(|line| font.encoded_width(&encode_latin1(line), use_kerning))
        .max()
        .unwrap_or(0);
    let ascent = font.glyph(b'M').bbox[3];
    (
        size * width as f64 / 1000.0,
        size * f64::from(ascent) / 1000.0,
    )
}

/// Measure device text with Adobe metrics.  Face 5 in R is the Symbol face;
/// the public FontFace enum has no fifth slot, so callers perform that mapping
/// before calling this function when necessary.  Width is the widest line in
/// points; ascent/descent are the capital-M ink distances used by GEStrHeight.
pub fn measure_postscript_text(
    text: &str,
    family: PostScriptFamily,
    face: FontFace,
    size: f32,
    use_kerning: bool,
) -> TextMetrics {
    let font = family.face_font(face);
    let (ascent, descent) = font.capital_m_points(size);
    TextMetrics {
        width: font.width_points(text, size, use_kerning),
        ascent,
        descent,
    }
}

/// Encode text into the device's bounded Latin-1 byte lattice.  This is the
/// same conversion used by measurement; multibyte transliteration remains the
/// documented portable subset.
pub fn encode_postscript_latin1(text: &str) -> Vec<u8> {
    encode_latin1(text)
}

/// Adjacent kern pairs in one already encoded line.  The usize is the index
/// of the first byte of the pair and the i16 is the AFM kern in 1/1000 em.
pub fn postscript_kern_positions(
    text: &str,
    family: PostScriptFamily,
    face: FontFace,
) -> Vec<(usize, i16)> {
    let font = family.face_font(face);
    let bytes = encode_latin1(text);
    let mut out = Vec::new();
    for index in 0..bytes.len().saturating_sub(1) {
        if let Some(pair) = font
            .kern_pairs
            .iter()
            .find(|pair| pair.first == bytes[index] && pair.second == bytes[index + 1])
        {
            out.push((index, pair.kern));
        }
    }
    out
}

/// Sum of unkered device-encoded glyph widths in 1/1000 em, exactly the
/// correction PostScriptTextKern applies before segmented output.
pub fn postscript_unkerned_width_units(
    text: &str,
    family: PostScriptFamily,
    face: FontFace,
) -> i32 {
    let font = family.face_font(face);
    encode_latin1(text)
        .iter()
        .map(|&byte| {
            let width = font.glyph(byte).width;
            if width == NA_SHORT {
                0
            } else {
                i32::from(width)
            }
        })
        .sum()
}

/// GEText exact-centering ink extents for one single-line Type 1 string.
pub fn postscript_vertical_extents(
    text: &str,
    family: PostScriptFamily,
    face: FontFace,
    size: f32,
) -> (f32, f32) {
    family.face_font(face).vertical_extents_points(text, size)
}

/// Measure explicitly through the Symbol face (R font face 5).
pub fn measure_symbol_text(text: &str, size: f32) -> TextMetrics {
    let font = symbol_font();
    let (ascent, descent) = font.capital_m_points(size);
    TextMetrics {
        width: font.width_points(text, size, false),
        ascent,
        descent,
    }
}

fn encoding_names() -> &'static [&'static str; 256] {
    static ENCODING: OnceLock<[&'static str; 256]> = OnceLock::new();
    ENCODING.get_or_init(|| {
        let mut names = Vec::with_capacity(256);
        for token in include_str!("../assets/afm/ISOLatin1.enc").split_whitespace() {
            if let Some(rest) = token.strip_prefix('/') {
                let name = rest.trim_end_matches(']').trim_end_matches(';');
                // The first slash token is the encoding array's own name.
                if name != "ISOLatin1Encoding" {
                    names.push(name);
                }
            }
        }
        assert_eq!(names.len(), 256, "ISOLatin1.enc must carry 256 glyph names");
        let boxed: Box<[&'static str; 256]> = names
            .into_iter()
            .map(|name| {
                // These names are immutable literals in the embedded encoding
                // file.  Leak one small copy per process rather than perform
                // fallible indexing in every glyph lookup.
                Box::leak(name.to_owned().into_boxed_str()) as &'static str
            })
            .collect::<Vec<_>>()
            .into_boxed_slice()
            .try_into()
            .expect("256 encoding names");
        *boxed
    })
}

fn latin1_positions() -> &'static BTreeMap<&'static str, Vec<u8>> {
    static POSITIONS: OnceLock<BTreeMap<&'static str, Vec<u8>>> = OnceLock::new();
    POSITIONS.get_or_init(|| {
        let mut map = BTreeMap::new();
        for (index, &name) in encoding_names().iter().enumerate() {
            if name != ".notdef" {
                map.entry(name).or_insert_with(Vec::new).push(index as u8);
            }
        }
        map
    })
}

fn field_value<'a>(fields: &[&'a str], key: &str) -> Option<&'a str> {
    fields.iter().find_map(|field| {
        let mut parts = field.trim().splitn(2, char::is_whitespace);
        if parts.next() == Some(key) {
            parts.next().map(str::trim)
        } else {
            None
        }
    })
}

fn parse_afm(data: &str, reencode_latin1: bool) -> AfmFont {
    let mut font_name = String::new();
    let mut glyphs = Box::new([GlyphMetrics::default(); 256]);
    let mut names_by_code: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut kern_specs = Vec::new();

    for line in data.lines() {
        if let Some(rest) = line.strip_prefix("FontName ") {
            font_name = rest.trim().to_owned();
        } else if line.starts_with("C ") {
            let fields: Vec<&str> = line.split(';').collect();
            let Some(code_text) = field_value(&fields, "C") else {
                continue;
            };
            let Some(width_text) = field_value(&fields, "WX") else {
                continue;
            };
            let Some(name) = field_value(&fields, "N") else {
                continue;
            };
            let Some(bbox_text) = field_value(&fields, "B") else {
                continue;
            };
            let width = width_text.parse::<i16>().unwrap_or(NA_SHORT);
            let mut bbox = [0; 4];
            for (target, value) in bbox.iter_mut().zip(bbox_text.split_whitespace()) {
                *target = value.parse().unwrap_or(0);
            }
            let mut positions = Vec::new();
            if reencode_latin1 {
                if let Some(encoded) = latin1_positions().get(name) {
                    positions.extend(encoded.iter().copied());
                }
            } else if let Ok(code) = code_text.trim().parse::<usize>()
                && code < 256
            {
                positions.push(code as u8);
            }
            for position in positions.iter().copied() {
                glyphs[position as usize] = GlyphMetrics { width, bbox };
            }
            if !positions.is_empty() {
                names_by_code.insert(name.to_owned(), positions);
            }
        } else if line.starts_with("KPX ") {
            let mut parts = line.split_whitespace();
            let _ = parts.next();
            if let (Some(first), Some(second), Some(kern)) =
                (parts.next(), parts.next(), parts.next())
                && first != "space"
                && second != "space"
            {
                kern_specs.push((
                    first.to_owned(),
                    second.to_owned(),
                    kern.parse::<i16>().unwrap_or(0),
                ));
            }
        }
    }

    if reencode_latin1 {
        // Latin-1 positions were inserted directly while reading glyph lines.
    } else {
        // FontSpecific encodings use the AFM C code as the output byte.
        // names_by_code is already populated only for in-range entries above.
    }

    let mut kern_pairs = Vec::new();
    for (first, second, kern) in kern_specs {
        let Some(first_positions) = names_by_code.get(&first) else {
            continue;
        };
        let Some(second_positions) = names_by_code.get(&second) else {
            continue;
        };
        for &first_byte in first_positions {
            for &second_byte in second_positions {
                kern_pairs.push(KernPair {
                    first: first_byte,
                    second: second_byte,
                    kern,
                });
            }
        }
    }

    AfmFont {
        font_name,
        glyphs,
        kern_pairs,
    }
}

/// Encode the Unicode scalar values representable in Latin-1.  This is the
/// bounded portable subset of GNU's iconv conversion; unrepresentable scalar
/// values contribute no width rather than aborting text measurement.
fn encode_latin1(text: &str) -> Vec<u8> {
    text.chars()
        .filter_map(|ch| {
            let code = u32::from(ch);
            if code <= 0xff {
                Some(code as u8)
            } else {
                match ch {
                    // Common macOS/libiconv transliterations used by GNU R's
                    // PDF/PostScript conversion fallback.
                    '…' => Some(b'.'),
                    '–' | '—' => Some(b'-'),
                    '‘' | '’' => Some(b'\''),
                    '“' | '”' => Some(b'"'),
                    '€' => None,
                    _ => None,
                }
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn width(text: &str, family: PostScriptFamily, face: FontFace) -> f32 {
        measure_postscript_text(text, family, face, 12.0, true).width
    }

    #[test]
    fn parses_core_afm_faces_and_kerning() {
        assert_eq!(helvetica_font(FontFace::Plain).font_name(), "Helvetica");
        assert!((width("WWW", PostScriptFamily::Helvetica, FontFace::Plain) - 33.984).abs() < 1e-5);
        assert!((width("iii", PostScriptFamily::Helvetica, FontFace::Plain) - 7.992).abs() < 1e-5);
        assert!(
            (width("hello", PostScriptFamily::Helvetica, FontFace::Plain) - 25.344).abs() < 1e-5
        );
        // A/V is kerned by -70/1000em; T/o by -120/1000em.
        assert!((width("AV", PostScriptFamily::Helvetica, FontFace::Plain) - 15.168).abs() < 1e-5);
        assert!((width("To", PostScriptFamily::Helvetica, FontFace::Plain) - 12.564).abs() < 1e-5);
        assert!((width("é", PostScriptFamily::Helvetica, FontFace::Plain) - 6.672).abs() < 1e-5);
    }

    #[test]
    fn measures_times_courier_and_symbol_faces() {
        assert!((width("WWW", PostScriptFamily::Times, FontFace::Plain) - 33.984).abs() < 1e-5);
        assert!((width("hello", PostScriptFamily::Times, FontFace::Plain) - 24.0).abs() < 1e-5);
        assert!((width("WWW", PostScriptFamily::Courier, FontFace::Bold) - 21.6).abs() < 1e-5);
        assert!((measure_symbol_text("WWW", 12.0).width - 27.648).abs() < 1e-5);
    }

    #[test]
    fn capital_m_metrics_match_gnu_string_height_inputs() {
        let helvetica = measure_postscript_text(
            "M",
            PostScriptFamily::Helvetica,
            FontFace::Plain,
            12.0,
            true,
        );
        assert!((helvetica.ascent - 8.616).abs() < 1e-5);
        let times =
            measure_postscript_text("M", PostScriptFamily::Times, FontFace::Plain, 12.0, true);
        assert!((times.ascent - 7.944).abs() < 1e-5);
        let courier =
            measure_postscript_text("M", PostScriptFamily::Courier, FontFace::Plain, 12.0, true);
        assert!((courier.ascent - 6.744).abs() < 1e-5);
    }

    #[test]
    fn parses_latin1_encoding_vector() {
        assert_eq!(encoding_names()[32], "space");
        assert_eq!(encoding_names()[65], "A");
        assert_eq!(encoding_names()[0xe9], "eacute");
        assert!(latin1_positions().contains_key("hyphen"));
    }
}
