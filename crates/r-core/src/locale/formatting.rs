//! Frozen conversion data for the portable C and native US profiles.
//! Values follow the pinned GNU R oracle (bac583951b, src/main/platform.c
//! do_localeconv) on macOS. The US fields also agree with the Ubuntu 24.04
//! glibc 2.39 localedata/locales/en_US definitions. Grouping is a byte
//! sequence, not printable decimal digits. C uses the oracle's CHAR_MAX.

use std::collections::HashMap;

type Environment = HashMap<String, Option<String>>;
const PORTABLE: bool = cfg!(any(target_arch = "wasm32", target_os = "android"));

const LOCALE_KEYS: [&str; 8] = [
    "LC_ALL",
    "LANG",
    "LC_MONETARY",
    "LC_NUMERIC",
    "LC_TIME",
    "LC_MESSAGES",
    "LC_CTYPE",
    "LC_COLLATE",
];

/// Build a locale environment snapshot from a caller-supplied lookup.
/// Portable targets (`wasm32`, `android`) always return an empty map.
pub fn environment_from_lookup(mut lookup: impl FnMut(&str) -> Option<String>) -> Environment {
    if PORTABLE {
        return Environment::new();
    }
    LOCALE_KEYS
        .into_iter()
        .map(|key| (key.to_owned(), lookup(key)))
        .collect()
}

/// A snapshot owned by the interpreter. Sys.setenv and Sys.unsetenv modify
/// this same map, so a later reset does not reread a different host locale.
/// Reads `std::env::var` only as the native host-process startup default.
pub fn environment() -> Environment {
    environment_from_lookup(|key| std::env::var(key).ok())
}

pub fn selected<'a>(env: &'a Environment, category: &str) -> &'a str {
    ["LC_ALL", category, "LANG"]
        .into_iter()
        .find_map(|key| env.get(key)?.as_deref().filter(|name| !name.is_empty()))
        .unwrap_or("C")
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum FormattingLocale {
    #[default]
    C,
    Posix,
    CUtf8,
    UsUtf8,
}

impl FormattingLocale {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "C" => Some(Self::C),
            "POSIX" => Some(Self::Posix),
            "C.UTF-8" => Some(Self::CUtf8),
            "en_US.UTF-8" if !PORTABLE => Some(Self::UsUtf8),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::C => "C",
            Self::Posix => "POSIX",
            Self::CUtf8 => "C.UTF-8",
            Self::UsUtf8 => "en_US.UTF-8",
        }
    }

    pub fn numeric(self) -> [&'static str; 3] {
        if self == Self::UsUtf8 {
            [".", ",", "\x03"]
        } else {
            [".", "", ""]
        }
    }

    pub fn monetary(self) -> [&'static str; 15] {
        if self == Self::UsUtf8 {
            [
                "USD ", "$", ".", ",", "\x03", "", "-", "2", "2", "1", "0", "1", "0", "1", "1",
            ]
        } else {
            [
                "", "", "", "", "", "", "", "127", "127", "127", "127", "127", "127", "127", "127",
            ]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn category_selection_obeys_posix_precedence_without_host_mutation() {
        let mut env = Environment::new();
        assert_eq!(selected(&env, "LC_MONETARY"), "C");
        env.insert("LANG".into(), Some("en_US.UTF-8".into()));
        env.insert("LC_MONETARY".into(), Some("POSIX".into()));
        assert_eq!(selected(&env, "LC_MONETARY"), "POSIX");
        env.insert("LC_ALL".into(), Some("C".into()));
        assert_eq!(selected(&env, "LC_MONETARY"), "C");
        env.insert("LC_ALL".into(), Some(String::new()));
        env.insert("LC_MONETARY".into(), None);
        assert_eq!(selected(&env, "LC_MONETARY"), "en_US.UTF-8");
        assert_eq!(FormattingLocale::parse("en_US.UTF-8").is_some(), !PORTABLE);
        assert!(FormattingLocale::parse("unsupported").is_none());
        let lookup = |key: &str| (key == "LC_TIME").then(|| "en_US.UTF-8".to_owned());
        let snapshot = environment_from_lookup(lookup);
        if PORTABLE {
            assert!(snapshot.is_empty());
        } else {
            assert_eq!(selected(&snapshot, "LC_TIME"), "en_US.UTF-8");
            assert_eq!(selected(&snapshot, "LC_NUMERIC"), "C");
        }
    }
}
