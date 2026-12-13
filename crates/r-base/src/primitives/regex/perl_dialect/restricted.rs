//! PCRE2_CASELESS_RESTRICT partitions Unicode simple folds by ASCII
//! membership. The only equivalence classes crossing U+007F are K/k/K
//! and S/s/ſ. Do not turn off case folding for other Unicode letters.
use super::{Endpoint, endpoint};

pub(super) fn literal(c: char) -> Option<&'static str> {
    match c {
        'k' | 'K' => Some("(?-i:[kK])"),
        's' | 'S' => Some("(?-i:[sS])"),
        'K' => Some("(?-i:K)"),
        'ſ' => Some("(?-i:ſ)"),
        _ => None,
    }
}

fn item(text: &str, at: usize, quoted: bool) -> Result<(char, usize), &'static str> {
    if quoted || matches!(text.as_bytes()[at], b'[' | b']') {
        let c = text[at..].chars().next().ok_or("missing character")?;
        return Ok((c, at + c.len_utf8()));
    }
    if let Some((Endpoint::Literal(c), end)) = endpoint(text.as_bytes(), at) {
        return Ok((c, end));
    }
    let c = match text.as_bytes().get(at + 1) {
        Some(b'n') => '\n',
        Some(b't') => '\t',
        Some(b'r') => '\r',
        Some(b'b') => '\x08',
        Some(b'f') => '\x0c',
        Some(b'a') => '\x07',
        Some(b'e') => '\x1b',
        _ => return Err("unsupported restricted class escape"),
    };
    Ok((c, at + 2))
}

// Stream at most two classes, independent of range width. ASCII letters
// need explicit partners, while U+017F and U+212A stay case-sensitive.
// Backend folding handles every other non-ASCII range without bridging
// into ASCII. Negation is applied by the caller after the union.
pub(super) fn class(
    text: &str,
    quoted: bool,
    more: bool,
    emit: &mut impl FnMut(&str),
) -> Result<(), &'static str> {
    let skip = |mut at: usize| {
        while more && matches!(text.as_bytes().get(at), Some(b' ' | b'\t')) {
            at += 1;
        }
        at
    };
    emit("(?:");
    let mut had_class = false;
    for unicode in [false, true] {
        let mut open = false;
        let mut span = |lo: u32, hi: u32| {
            if lo > hi {
                return;
            }
            if !open {
                if had_class {
                    emit("|");
                }
                emit(if unicode { "(?i-x:[" } else { "(?-ix:[" });
                open = true;
                had_class = true;
            }
            emit(&format!(r"\x{{{lo:x}}}"));
            if hi != lo {
                emit(&format!(r"-\x{{{hi:x}}}"));
            }
        };
        let mut at = skip(0);
        while at < text.len() {
            let (lo, end) = item(text, at, quoted)?;
            at = skip(end);
            let hi =
                if !quoted && text.as_bytes().get(at) == Some(&b'-') && skip(at + 1) < text.len() {
                    let (hi, end) = item(text, skip(at + 1), false)?;
                    at = skip(end);
                    hi
                } else {
                    lo
                };
            if hi < lo {
                return Err("range out of order in character class");
            }
            let (lo, hi) = (lo as u32, hi as u32);
            if unicode {
                for (first, last) in [(128, 0x17e), (0x180, 0x2129), (0x212b, 0x10ffff)] {
                    span(lo.max(first), hi.min(last));
                }
            } else {
                span(lo, hi.min(127));
                for (first, last) in [('A', 'Z'), ('a', 'z')] {
                    let a = lo.max(first as u32);
                    let b = hi.min(last as u32);
                    if a <= b {
                        span(a ^ 32, b ^ 32);
                    }
                }
                for value in [0x17f, 0x212a] {
                    if (lo..=hi).contains(&value) {
                        span(value, value);
                    }
                }
            }
        }
        if open {
            emit("])");
        }
    }
    emit(")");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::super::compile_perl;
    use r_core::heap::Heap;

    #[test]
    fn restricted_folds_preserve_ascii_boundaries_and_other_unicode_pairs() {
        let mut heap = Heap::new();
        // Pinned PCRE2 via grepl(..., perl=TRUE) in this subject order.
        let chars = ["k", "K", "K", "s", "S", "ſ", "x", "é", "É", "Å", "Å"];
        for (pattern, expected) in [
            ("(?i)k", "11100000000"),
            ("(?ir)k", "11000000000"),
            ("(?ir)ſ", "00000100000"),
            ("(?ir)[ks]", "11011000000"),
            ("(?ir)[^a-z]", "00100101111"),
            ("(?ir)[a-zK]", "11111010000"),
            (r"(?ir)[\x{80}-\x{3000}]", "00100101111"),
            (r"(?ir)[\x4b-S]", "11011000000"),
            (r"(?ir)\x{212a}", "00100000000"),
            (r"(?ir)\Qk\E", "11000000000"),
            ("(?ir)[é]", "00000001100"),
            ("(?ir)Å", "00000000011"),
            ("(?ir)(?-r:k)", "11100000000"),
            ("(?ir)(?^i:k)", "11100000000"),
            ("(?i)(?r:k)|s", "11011100000"),
            ("(?r)k", "10000000000"),
            ("(?ir)(?<ks>k)", "11000000000"),
        ] {
            let re = compile_perl(&mut heap, pattern, false, false).unwrap();
            let actual: String = chars
                .iter()
                .map(|x| {
                    if re.is_match(&mut heap, x).unwrap() {
                        '1'
                    } else {
                        '0'
                    }
                })
                .collect();
            assert_eq!(actual, expected, "{pattern}");
        }
        // A backreference needs run-time comparison of the captured text.
        assert!(compile_perl(&mut heap, r"(?ir)(.)\1", false, false).is_err());
    }

    #[test]
    fn single_scalar_script_groups_share_dot_rules_but_never_discard_run_constraints() {
        let mut heap = Heap::new();
        for group in ["script_run", "sr", "atomic_script_run", "asr"] {
            let pattern = format!("(*{group}:.)");
            assert!(super::super::diagnose(&pattern, true).is_none());
            let re = compile_perl(&mut heap, &pattern, false, false).unwrap();
            for c in ["a", "あ", "\u{378}", "\u{e000}", "\u{10ffff}"] {
                assert!(re.is_match(&mut heap, c).unwrap());
            }
            assert!(!re.is_match(&mut heap, "\n").unwrap());
            for body in [".+", "..", "a|b", r"\X"] {
                assert!(
                    compile_perl(&mut heap, &format!("(*{group}:{body})"), false, false).is_err()
                );
            }
        }
    }
}
