#![forbid(unsafe_code)]
//! Session locale detection for the portable runtime.
//!
//! GNU R initializes its C locale from the process environment at session
//! startup. The pure runtime needs the same answer in data rather than a
//! hard-coded platform assumption: the character-translation lattice cares
//! about LC_CTYPE's codeset, while the reporting primitives expose the
//! locale categories separately.

/// The native single/multibyte encoding families rport can honor exactly.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NativeEncoding {
    /// POSIX/C — bytes outside ASCII are not representable in the native encoding.
    Ascii,
    /// ISO-8859-1 single-byte locale.
    Latin1,
    /// UTF-8 multibyte locale. This is the portable/embedder default.
    #[default]
    Utf8,
}

impl NativeEncoding {
    /// Classify one POSIX locale name by its normalized charset suffix.
    /// Unknown or explicitly empty locales conservatively follow POSIX/C;
    /// the UTF-8 spellings cover both `en_US.UTF-8` and macOS's bare `UTF-8`.
    pub fn from_locale(locale: &str) -> Self {
        let normalized = locale
            .chars()
            .map(|ch| ch.to_ascii_lowercase())
            .filter(|ch| ch.is_ascii_alphanumeric())
            .collect::<String>();
        if normalized.contains("utf8") {
            return Self::Utf8;
        }
        if normalized.contains("iso88591") || normalized.contains("latin1") {
            return Self::Latin1;
        }
        Self::Ascii
    }
}

fn non_empty_env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

/// The LC_CTYPE locale selected at process startup, following POSIX
/// precedence exactly: nonempty LC_ALL, then LC_CTYPE, then LANG, then C.
#[cfg(not(target_arch = "wasm32"))]
pub fn initial_ctype_locale() -> String {
    non_empty_env("LC_ALL")
        .or_else(|| non_empty_env("LC_CTYPE"))
        .or_else(|| non_empty_env("LANG"))
        .unwrap_or_else(|| "C".to_owned())
}

/// Browser sessions have no host locale; the portable runtime's native
/// encoding contract is UTF-8 there.
#[cfg(target_arch = "wasm32")]
pub fn initial_ctype_locale() -> String {
    "UTF-8".to_owned()
}
