#![forbid(unsafe_code)]
//! GNU R's portable wide character classes (src/main/rlocale.c).
//! Use the same intervals on native, Android and wasm, independent of libc.

use super::identifier::{identifier_alnum, identifier_alpha};
mod tables;

fn contains(table: &[(u32, u32)], ch: char) -> bool {
    let code = u32::from(ch);
    let i = table.partition_point(|&(_, last)| last < code);
    table.get(i).is_some_and(|&(first, _)| first <= code)
}

/// TRE only adds case counterparts for upper/lower pattern members.
/// Titlecase characters may have both mappings without being in either class.
pub(crate) fn is_cased(ch: char) -> bool {
    contains(tables::UPPER, ch) || contains(tables::LOWER, ch)
}

type Predicate = fn(char) -> bool;

/// Shared by charClass and TRE. A regex stores a mask of table indices,
/// never an expanded copy of thousands of Unicode intervals.
pub(crate) const CLASSES: &[(&str, Predicate)] = &[
    ("alpha", identifier_alpha),
    ("alnum", identifier_alnum),
    ("digit", |ch| ch.is_ascii_digit()),
    ("upper", |ch| contains(tables::UPPER, ch)),
    ("lower", |ch| contains(tables::LOWER, ch)),
    ("xdigit", |ch| contains(tables::XDIGIT, ch)),
    ("space", |ch| contains(tables::SPACE, ch)),
    ("print", |ch| contains(tables::PRINT, ch)),
    ("graph", |ch| {
        contains(tables::PRINT, ch) && !contains(tables::SPACE, ch)
    }),
    ("blank", |ch| contains(tables::BLANK, ch)),
    ("cntrl", |ch| contains(tables::CNTRL, ch)),
    ("punct", |ch| contains(tables::PUNCT, ch)),
];

/// Resolve a wctype name once, before walking a string or vector of code points.
pub fn predicate(name: &str) -> Option<Predicate> {
    CLASSES
        .iter()
        .find(|&&(class, _)| class == name)
        .map(|&(_, test)| test)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portable_classes_match_gnu_over_the_full_unicode_range() {
        // For cp <- 0:1114111, length and sum(as.double(which(utils::charClass(cp, cl))))
        // under the pinned GNU R with portable Ri18n tables.
        for (name, count, sum) in [
            ("upper", 1791, 82703732_u64),
            ("lower", 2155, 96075581_u64),
            ("alpha", 132117, 13905570029_u64),
            ("digit", 10, 535_u64),
            ("xdigit", 22, 1549_u64),
            ("space", 21, 124876_u64),
            ("print", 281325, 152709903868_u64),
            ("graph", 281311, 152709795519_u64),
            ("blank", 15, 108359_u64),
            ("cntrl", 67, 21747_u64),
            ("punct", 11713, 982029920_u64),
            ("alnum", 132127, 13905570564_u64),
        ] {
            let test = predicate(name).unwrap();
            let mut observed = (0, 0_u64);
            for code in 0..=0x10ffff {
                if char::from_u32(code).is_some_and(test) {
                    observed.0 += 1;
                    observed.1 += u64::from(code) + 1;
                }
            }
            assert_eq!(observed, (count, sum), "{name}");
        }
        assert!(predicate("Alpha").is_none());
    }
}
