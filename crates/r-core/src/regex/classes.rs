//! Bracket expressions share one match operation across plain, tagged
//! and approximate TRE searches. Only the explicit members occupy storage.
use crate::support::wctype::{CLASSES, is_cased};
use crate::unicode_case::{mapped_range_contains, simple_lowercase, simple_uppercase};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Classes {
    names: u16,
    pub(super) folded_literal: bool,
    ignore_case: bool,
    named_ignore_case: bool,
    single_byte: bool,
}

const _: () = assert!(CLASSES.len() <= u16::BITS as usize);

impl Classes {
    pub(crate) fn single(name: &str) -> Self {
        let i = CLASSES
            .iter()
            .position(|&(class, _)| class == name)
            .expect("built-in class");
        Self {
            names: 1 << i,
            ..Self::default()
        }
    }

    pub(crate) fn consume(&mut self, chars: &[char]) -> Option<usize> {
        let tail = chars.strip_prefix(&['[', ':'])?;
        for (i, &(class, _)) in CLASSES.iter().enumerate() {
            let end = class.len();
            if tail.get(end..end + 2) == Some(&[':', ']'])
                && tail[..end].iter().copied().eq(class.chars())
            {
                self.names |= 1 << i;
                return Some(end + 4);
            }
        }
        None
    }

    fn named(self, ch: char) -> bool {
        let mut bits = self.names;
        while bits != 0 {
            let (_, test) = CLASSES[bits.trailing_zeros() as usize];
            if test(ch) {
                return true;
            }
            bits &= bits - 1;
        }
        false
    }

    pub(crate) fn matches(self, ch: char, ranges: &[(char, char)], chars: &[char]) -> bool {
        if chars.contains(&ch) || ranges.iter().any(|&(lo, hi)| lo <= ch && ch <= hi) {
            return true;
        }
        // tre_expand_ctype enumerates only 0..255 in a single-byte
        // locale, even for explicitly UTF-8-marked wide subjects.
        if self.names != 0
            && (!self.single_byte || u32::from(ch) <= 255)
            && (self.named(ch)
                || self.named_ignore_case
                    && (self.named(simple_lowercase(ch)) || self.named(simple_uppercase(ch))))
        {
            return true;
        }
        self.ignore_case
            && (chars
                .iter()
                .any(|&c| (simple_lowercase(c) == ch || simple_uppercase(c) == ch) && is_cased(c))
                || ranges
                    .iter()
                    .any(|&(lo, hi)| mapped_range_contains(lo, hi, ch)))
    }
}

impl super::Node {
    pub(crate) fn configure_classes(
        &mut self,
        ignore_case: bool,
        single_byte: bool,
        wide_named_case: Option<bool>,
    ) {
        use super::Node;
        match self {
            Node::Char(c) if ignore_case => {
                let (lo, hi) = (simple_lowercase(*c), simple_uppercase(*c));
                if lo != hi && is_cased(*c) {
                    // A caseless literal is one transition. Expanding it to
                    // two alternatives multiplies the tagged state space.
                    *self = Node::Class {
                        negate: false,
                        classes: Classes {
                            ignore_case: true,
                            folded_literal: true,
                            ..Classes::default()
                        },
                        ranges: vec![],
                        chars: vec![*c],
                    };
                }
            }
            Node::Class { classes, .. } => {
                // TRE expands narrow named classes while parsing. Wide
                // named classes are tested at match time with the original
                // REG_ICASE, independently of scoped literal/range folding.
                classes.named_ignore_case = classes.names != 0
                    && if single_byte {
                        ignore_case
                    } else {
                        wide_named_case.unwrap_or(ignore_case)
                    };
                classes.ignore_case = ignore_case;
                classes.single_byte = single_byte && classes.names != 0;
            }
            _ => {}
        }
    }
}
