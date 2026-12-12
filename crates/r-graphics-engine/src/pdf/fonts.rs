//! PDF file-device fonts. The generic scene exporter keeps its embedded
//! Unicode fonts. The R PDF device additionally selects the Type 1 faces
//! it measures with AFM data and the Japan1 CID family.

use super::{FontFace, PlotParameters, Write, io};
use crate::afm::{
    PostScriptFamily, encode_postscript_latin1, postscript_dimensions, postscript_kern_positions,
};

#[derive(Clone, Copy)]
pub enum PdfFamily {
    Type1(PostScriptFamily),
    /// The runtime supplies the same display-column table that it uses
    /// for strwidth, independent of host locale and installed fonts.
    Japan1(fn(&str) -> usize),
}

impl PdfFamily {
    pub(super) fn for_text(self, text: &str, params: &PlotParameters) -> Option<Self> {
        let selected = params.font_family.map_or(self, Self::Type1);
        // Preserve the engine's embedded Unicode path for text outside
        // the selected device encoding. Never drop a character in encoding.
        let max = match selected {
            Self::Japan1(_) => 0xffff,
            Self::Type1(_) => 0xff,
        };
        text.chars()
            .all(|ch| u32::from(ch) <= max && !ch.is_control())
            .then_some(selected)
    }

    pub(super) fn name(self, face: FontFace) -> &'static str {
        match self {
            Self::Type1(family) => family.postscript_font_name(face),
            Self::Japan1(_) => match face {
                FontFace::Plain => "KozMinPro-Regular-Acro",
                FontFace::Bold => "KozMinPro-Regular-Acro,Bold",
                FontFace::Italic => "KozMinPro-Regular-Acro,Italic",
                FontFace::BoldItalic => "KozMinPro-Regular-Acro,BoldItalic",
            },
        }
    }

    pub(super) fn width(self, text: &str, face: FontFace, size: f64, kerning: bool) -> f64 {
        match self {
            Self::Type1(family) => postscript_dimensions(text, family, face, size, kerning).0,
            Self::Japan1(columns) => size * 0.5 * columns(text) as f64,
        }
    }

    pub(super) fn write_resource(self, out: &mut impl Write, name: &str) -> io::Result<()> {
        // Only the fixed names above can reach a PDF name token.
        match self {
            Self::Type1(family) => {
                let encoding = if matches!(
                    family,
                    PostScriptFamily::Symbol | PostScriptFamily::ZapfDingbats
                ) {
                    ""
                } else {
                    " /Encoding /WinAnsiEncoding"
                };
                write!(
                    out,
                    "<< /Type /Font /Subtype /Type1 /BaseFont /{name}{encoding} >>"
                )
            }
            // UniJIS-UCS2-H maps Unicode directly into Adobe-Japan1, so
            // this backend needs neither system codecs nor a local font.
            Self::Japan1(_) => write!(
                out,
                "<< /Type /Font /Subtype /Type0 /BaseFont /{name}
 /Encoding /UniJIS-UCS2-H /DescendantFonts [<< /Type /Font /Subtype /CIDFontType0
 /BaseFont /{name} /CIDSystemInfo << /Registry (Adobe) /Ordering (Japan1) /Supplement 4 >>
 /FontDescriptor << /Type /FontDescriptor /FontName /{name} /Flags 6
 /FontBBox [-195 -272 1110 1075] /ItalicAngle 0 /Ascent 1075 /Descent -272
 /CapHeight 740 /StemV 72 /XHeight 502 >>
 /DW 1000 /W [1 632 500 8718 [500 500]] >>] >>"
            ),
        }
    }

    pub(super) fn write_run(
        self,
        out: &mut impl Write,
        text: &str,
        face: FontFace,
        kerning: bool,
    ) -> io::Result<()> {
        match self {
            Self::Japan1(_) => {
                out.write_all(b"<")?;
                for unit in text.encode_utf16() {
                    write!(out, "{unit:04X}")?;
                }
                out.write_all(b"> Tj")
            }
            Self::Type1(family) => {
                let bytes = encode_postscript_latin1(text);
                let pairs = if kerning {
                    postscript_kern_positions(text, family, face)
                } else {
                    Vec::new()
                };
                out.write_all(b"[<")?;
                let mut pairs = pairs.into_iter().peekable();
                for (i, byte) in bytes.iter().enumerate() {
                    write!(out, "{byte:02X}")?;
                    if let Some((_, adjust)) = pairs.next_if(|&(at, _)| at == i) {
                        write!(out, "> {} <", -i32::from(adjust))?;
                    }
                }
                out.write_all(b">] TJ")
            }
        }
    }
}
