//! Shared font bytes and layout metrics, independent of a rendering backend.
//!
//! The bundled DejaVu family supplies real plain, bold, oblique, and
//! bold-oblique faces. Custom one-face books use that face for every logical
//! style. Complex-script shaping is not provided here.
use crate::{FontFace, TextMetrics};
#[cfg(any(target_arch = "wasm32", test))]
use std::io::{self, Read};
use std::sync::{Arc, OnceLock};

/// Ink bounds for one glyph in baseline coordinates.  Advances and line
/// metrics are deliberately kept separate: plotmath uses the ink box when
/// placing accents and scripts, while rows continue to advance by the font's
/// horizontal metrics.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct GlyphInkMetrics {
    pub x_min: f32,
    pub y_min: f32,
    pub width: f32,
    pub height: f32,
    pub advance_width: f32,
}

struct FontData {
    bytes: Arc<Vec<u8>>,
    metrics: OnceLock<Option<fontdue::Font>>,
}

impl FontData {
    fn parsed_font(&self) -> Option<&fontdue::Font> {
        self.metrics
            .get_or_init(|| {
                fontdue::Font::from_bytes(self.bytes.as_slice(), fontdue::FontSettings::default())
                    .ok()
            })
            .as_ref()
    }
}

#[derive(Clone)]
pub struct FontBook {
    faces: [Arc<FontData>; 4],
}
impl std::fmt::Debug for FontBook {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FontBook").finish_non_exhaustive()
    }
}
impl FontBook {
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self, String> {
        let metrics = fontdue::Font::from_bytes(bytes.as_slice(), fontdue::FontSettings::default())
            .map_err(|error| error.to_string())?;
        let face = Arc::new(FontData {
            bytes: Arc::new(bytes),
            metrics: OnceLock::from(Some(metrics)),
        });
        Ok(Self {
            faces: std::array::from_fn(|_| Arc::clone(&face)),
        })
    }
    pub fn bytes(&self) -> Arc<Vec<u8>> {
        self.bytes_for_face(FontFace::Plain)
    }
    pub fn glyph_index(&self, ch: char) -> u16 {
        self.glyph_index_for_face(ch, FontFace::Plain)
    }
    fn face_index(face: FontFace) -> usize {
        match face {
            FontFace::Plain => 0,
            FontFace::Bold => 1,
            FontFace::Italic => 2,
            FontFace::BoldItalic => 3,
        }
    }
    pub fn bytes_for_face(&self, face: FontFace) -> Arc<Vec<u8>> {
        Arc::clone(&self.faces[Self::face_index(face)].bytes)
    }
    pub fn glyph_index_for_face(&self, ch: char, face: FontFace) -> u16 {
        self.faces[Self::face_index(face)]
            .parsed_font()
            .map_or(0, |font| font.lookup_glyph_index(ch))
    }
    pub fn advance_width_for_face(&self, ch: char, size: f32, face: FontFace) -> f32 {
        self.faces[Self::face_index(face)]
            .parsed_font()
            .map_or(0.0, |font| {
                font.metrics(ch, normalized_size(size)).advance_width
            })
    }
    pub fn advance_width(&self, ch: char, size: f32) -> f32 {
        self.faces[Self::face_index(FontFace::Plain)]
            .parsed_font()
            .map_or(0.0, |font| font.metrics(ch, size).advance_width)
    }
    pub fn glyph_ink_metrics(&self, ch: char, size: f32) -> GlyphInkMetrics {
        let Some(font) = self.faces[Self::face_index(FontFace::Plain)].parsed_font() else {
            return GlyphInkMetrics {
                x_min: 0.0,
                y_min: 0.0,
                width: 0.0,
                height: 0.0,
                advance_width: 0.0,
            };
        };
        let m = font.metrics(ch, normalized_size(size));
        GlyphInkMetrics {
            x_min: m.bounds.xmin,
            y_min: m.bounds.ymin,
            width: m.bounds.width,
            height: m.bounds.height,
            advance_width: m.advance_width,
        }
    }
    /// Advance width and visible vertical bounds, for mathematical composition.
    pub fn measure_math_text(&self, text: &str, size: f32, face: FontFace) -> TextMetrics {
        let size = normalized_size(size);
        let mut out = TextMetrics::default();
        let mut has_ink = false;
        let Some(font) = self.faces[Self::face_index(face)].parsed_font() else {
            return out;
        };
        for ch in text.chars().filter(|c| !c.is_control()) {
            let m = font.metrics(ch, size);
            let ink = GlyphInkMetrics {
                x_min: m.bounds.xmin,
                y_min: m.bounds.ymin,
                width: m.bounds.width,
                height: m.bounds.height,
                advance_width: m.advance_width,
            };
            out.width += ink.advance_width;
            if ink.height > 0. {
                if has_ink {
                    out.ascent = out.ascent.max(ink.y_min + ink.height);
                    out.descent = out.descent.max(-ink.y_min);
                } else {
                    // Glyph metrics may have negative descent (e.g. an accent
                    // entirely above the baseline). GNU R uses that signed
                    // depth to position accents without adding an extra gap.
                    out.ascent = ink.y_min + ink.height;
                    out.descent = -ink.y_min;
                    has_ink = true;
                }
            }
        }
        out
    }
    pub fn measure_text(&self, text: &str, size: f32, face: FontFace) -> TextMetrics {
        let size = normalized_size(size);
        let Some(font) = self.faces[Self::face_index(face)].parsed_font() else {
            return TextMetrics::default();
        };
        let line = font.horizontal_line_metrics(size);
        TextMetrics {
            width: text
                .chars()
                .filter(|c| !c.is_control())
                .map(|c| font.metrics(c, size).advance_width)
                .sum(),
            ascent: line.map_or(size * 0.8, |m| m.ascent),
            descent: line.map_or(size * 0.2, |m| -m.descent),
        }
    }
}
impl Default for FontBook {
    fn default() -> Self {
        default_font_book().clone()
    }
}

pub fn normalized_size(size: f32) -> f32 {
    if size.is_finite() && size > 0.0 {
        size
    } else {
        12.0
    }
}

/// Stream each original face without retaining a second uncompressed archive.
/// The dictionary and total output are bounded independently of stream headers.
#[cfg(any(target_arch = "wasm32", test))]
fn decompress_bundled_fonts(compressed: &[u8], lengths: [usize; 4]) -> io::Result<[Vec<u8>; 4]> {
    let total = lengths
        .into_iter()
        .try_fold(0usize, usize::checked_add)
        .filter(|total| *total <= 2_741_468)
        .ok_or_else(|| io::Error::other("bundled font length overflow"))?;
    let mut input =
        lzma_rust2::XzReader::new_mem_limit(compressed, false, 2048).take(total as u64 + 1);
    let mut faces: [Vec<u8>; 4] = std::array::from_fn(|_| Vec::new());
    for (face, length) in faces.iter_mut().zip(lengths) {
        face.try_reserve_exact(length).map_err(io::Error::other)?;
        face.resize(length, 0);
        input.read_exact(face)?;
    }
    if input.read(&mut [0])? != 0 {
        return Err(io::Error::other("bundled font length mismatch"));
    }
    Ok(faces)
}

/// Deterministic bundled font shared by every platform and renderer.
/// DejaVu Sans covers the mathematical operators used by plotmath.
pub fn default_font_book() -> &'static FontBook {
    static FONT: OnceLock<FontBook> = OnceLock::new();
    FONT.get_or_init(|| {
        // Keep the browser download compressed. Native hosts can page the
        // installed face data directly without decoding XZ on the render thread.
        #[cfg(target_arch = "wasm32")]
        let bytes = decompress_bundled_fonts(
            include_bytes!("../assets/DejaVuSans.faces.xz"),
            [757_076, 705_684, 635_416, 643_292],
        )
        .expect("bundled archive preserves every original DejaVu font byte");
        #[cfg(not(target_arch = "wasm32"))]
        let bytes = [
            include_bytes!("../assets/DejaVuSans.ttf").as_slice(),
            include_bytes!("../assets/DejaVuSans-Bold.ttf").as_slice(),
            include_bytes!("../assets/DejaVuSans-Oblique.ttf").as_slice(),
            include_bytes!("../assets/DejaVuSans-BoldOblique.ttf").as_slice(),
        ]
        .map(<[u8]>::to_vec);
        FontBook {
            faces: bytes.map(|bytes| {
                Arc::new(FontData {
                    bytes: Arc::new(bytes),
                    metrics: OnceLock::new(),
                })
            }),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bundled_fonts_preserve_original_ttf_bytes_for_all_faces() {
        let book = default_font_book();
        assert!(Arc::ptr_eq(
            &book.bytes(),
            &book.bytes_for_face(FontFace::Plain)
        ));
        let decoded = decompress_bundled_fonts(
            include_bytes!("../assets/DejaVuSans.faces.xz"),
            [757_076, 705_684, 635_416, 643_292],
        )
        .unwrap();
        for ((face, original), from_archive) in [
            (
                FontFace::Plain,
                include_bytes!("../assets/DejaVuSans.ttf").as_slice(),
            ),
            (
                FontFace::Bold,
                include_bytes!("../assets/DejaVuSans-Bold.ttf").as_slice(),
            ),
            (
                FontFace::Italic,
                include_bytes!("../assets/DejaVuSans-Oblique.ttf").as_slice(),
            ),
            (
                FontFace::BoldItalic,
                include_bytes!("../assets/DejaVuSans-BoldOblique.ttf").as_slice(),
            ),
        ]
        .into_iter()
        .zip(decoded)
        {
            assert_eq!(from_archive, original, "{face:?}");
            let bytes = book.bytes_for_face(face);
            assert_eq!(bytes.as_slice(), original, "{face:?}");
            assert!(Arc::ptr_eq(
                &bytes,
                &default_font_book().bytes_for_face(face)
            ));
        }
    }

    #[test]
    fn bundled_font_decode_rejects_wrong_lengths_and_truncated_archive() {
        let compressed = include_bytes!("../assets/DejaVuSans.faces.xz");
        assert!(
            decompress_bundled_fonts(compressed, [757_075, 705_684, 635_416, 643_292]).is_err()
        );
        assert!(
            decompress_bundled_fonts(compressed, [757_077, 705_684, 635_416, 643_292]).is_err()
        );
        assert!(
            decompress_bundled_fonts(
                &compressed[..compressed.len() - 1],
                [757_076, 705_684, 635_416, 643_292]
            )
            .is_err()
        );
        assert!(decompress_bundled_fonts(compressed, [usize::MAX, 0, 0, 0]).is_err());
    }

    #[test]
    fn metrics_use_actual_advances_and_baseline() {
        let font = FontBook::default();
        let narrow = font.measure_text("iii", 20., FontFace::Plain);
        let wide = font.measure_text("WWW", 20., FontFace::Plain);
        assert!(wide.width > narrow.width * 2.);
        assert!(wide.ascent > 0. && wide.descent > 0.);
        assert_eq!(font.measure_text("", 20., FontFace::Plain).width, 0.);
        assert_eq!(
            font.measure_text("W", 40., FontFace::Plain).width,
            font.measure_text("W", 20., FontFace::Plain).width * 2.
        );
    }
    #[test]
    fn older_scene_text_parameters_default_to_plain() {
        let params = crate::PlotParameters::default();
        let mut value = serde_json::to_value(params).unwrap();
        value.as_object_mut().unwrap().remove("font_face");
        let decoded: crate::PlotParameters = serde_json::from_value(value).unwrap();
        assert_eq!(decoded.font_face, FontFace::Plain);
    }

    #[test]
    fn bundled_font_covers_plotmath_operators_and_greek() {
        let font = default_font_book();
        for ch in "αβγδεζηθικλμνξοπρστυφχψω∑∏∫∂∇∞≠≤≥±×÷∈≈".chars()
        {
            assert_ne!(font.glyph_index(ch), 0, "missing glyph: {ch}");
        }
    }

    #[test]
    fn invalid_custom_font_is_rejected() {
        assert!(FontBook::from_bytes(vec![1, 2, 3]).is_err());
    }

    #[test]
    fn glyph_ink_box_is_available_alongside_advance() {
        let font = FontBook::default();
        let glyph = font.glyph_ink_metrics('A', 20.);
        assert!(glyph.width > 0. && glyph.height > 0.);
        assert!(glyph.advance_width >= glyph.width);
        assert_eq!(font.glyph_ink_metrics(' ', 20.).width, 0.);
    }
}
