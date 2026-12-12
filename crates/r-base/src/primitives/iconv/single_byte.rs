// Explicit iconv conversion is separate from translateChar. In particular
// ISO-8859-1 keeps C1 controls while Windows-1252 has a different C1 map.
use super::mappings::MAPPINGS;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct CodePage(usize);

impl CodePage {
    pub(super) fn lookup(lower: &str) -> Option<Self> {
        let alias = match lower {
            "latin2" | "latin-2" => "iso-8859-2",
            "latin3" | "latin-3" => "iso-8859-3",
            "latin4" | "latin-4" => "iso-8859-4",
            "latin5" | "latin-5" => "iso-8859-9",
            "latin6" | "latin-6" => "iso-8859-10",
            "latin7" | "latin-7" => "iso-8859-13",
            "latin8" | "latin-8" => "iso-8859-14",
            "latin9" | "latin-9" => "iso-8859-15",
            "latin10" | "latin-10" => "iso-8859-16",
            other => other,
        };
        MAPPINGS
            .iter()
            .position(|(name, _)| {
                name.eq_ignore_ascii_case(alias)
                    || name
                        .strip_prefix("CP")
                        .is_some_and(|number| alias.strip_prefix("windows-") == Some(number))
                    || name.strip_prefix("ISO-8859-").is_some_and(|number| {
                        alias.strip_prefix("iso8859-") == Some(number)
                            || alias.strip_prefix("iso_8859-") == Some(number)
                    })
            })
            .map(Self)
    }

    pub(super) fn decode(self, byte: u8) -> Option<u32> {
        if byte.is_ascii() {
            return Some(u32::from(byte));
        }
        let scalar = MAPPINGS[self.0].1[usize::from(byte - 128)];
        (scalar != 0).then_some(u32::from(scalar))
    }

    pub(super) fn encode(self, scalar: u32) -> Option<u8> {
        if scalar < 128 {
            return Some(scalar as u8);
        }
        let scalar = u16::try_from(scalar).ok()?;
        let values = &MAPPINGS[self.0].1;
        values
            .iter()
            .position(|&c| c == scalar)
            .map(|i| 128 + i as u8)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_defined_single_bytes_round_trip() {
        for (name, _) in MAPPINGS {
            let page = CodePage::lookup(&name.to_ascii_lowercase()).unwrap();
            for byte in u8::MIN..=u8::MAX {
                if let Some(scalar) = page.decode(byte) {
                    assert_eq!(page.encode(scalar), Some(byte), "{name} {byte:#x}");
                }
            }
            assert_eq!(page.encode(0x1f680), None);
        }
    }

    #[test]
    fn c1_controls_and_windows_punctuation_are_distinct() {
        let page = CodePage::lookup("windows-1252").unwrap();
        assert_eq!(page.decode(0x80), Some(0x20ac));
        assert_eq!(page.decode(0x81), None);
        assert_eq!(page.encode(0x80), None);
        assert_eq!(CodePage::lookup("cp1252"), Some(page));
        assert_eq!(CodePage::lookup("iso-8859-12"), None);
    }
}
