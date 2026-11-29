use std::io;
use std::path::Path;

/// Match golden_path in scripts/conformance_parity.sh. Most UTF-8 cases
/// share the C-locale golden; a few have an override or exist only in UTF-8.
pub fn read_golden(root: &Path, stem: &str) -> io::Result<String> {
    let ctype = std::env::var("RPORT_CONFORMANCE_CTYPE").unwrap_or_else(|_| "en_US.UTF-8".into());
    let ctype = ctype.to_ascii_lowercase();
    let file = format!("{stem}.out");
    if ctype.contains("utf-8") || ctype.contains("utf8") {
        match std::fs::read_to_string(root.join("golden_utf8").join(&file)) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            result => return result,
        }
    }
    std::fs::read_to_string(root.join("golden").join(file))
}

/// Only CR and trailing C-locale whitespace are insignificant. In
/// particular, preserve leading spaces and non-breaking spaces.
pub fn normalize(output: &str) -> String {
    let output = output.replace('\r', "");
    output
        .split('\n')
        .map(|line| line.trim_end_matches([' ', '\t', '\x0b', '\x0c']))
        .collect::<Vec<_>>()
        .join("\n")
        .trim_end_matches('\n')
        .to_owned()
}

#[test]
fn normalization_preserves_significant_spaces() {
    assert_eq!(normalize("  a  \r\nb\u{a0}\t\n\n"), "  a\nb\u{a0}");
}
