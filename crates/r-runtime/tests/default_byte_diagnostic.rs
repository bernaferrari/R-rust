//! Native regression for the default byte-diagnostic contract —
//! the same rows the browser harness checks through the wasm boundary.
//! GNU's errbuf is byte-oriented: an uncaught error composes
//! `Error in <call> : <message>` over the raw message bytes and writes
//! the composition back where geterrmessage reads it, while the host
//! projection escapes invalid bytes as literal `\xNN` sequences rather
//! than replacement characters.

use r_runtime::embed::{PureSession, RValue};

fn decode_escaped(value: &str) -> String {
    let mut result = String::new();
    let mut chars = value.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            result.push(ch);
            continue;
        }
        let escaped = chars.next();
        assert!(escaped.is_some(), "terminated escape");
        let Some(escaped) = escaped else {
            break;
        };
        result.push(match escaped {
            '\\' => '\\',
            'n' => '\n',
            'r' => '\r',
            't' => '\t',
            other => {
                assert!(
                    matches!(other, '\\' | 'n' | 'r' | 't'),
                    "unknown escape {other}"
                );
                other
            }
        });
    }
    result
}

#[test]
fn default_byte_diagnostic_rows_match_oracle() {
    let rows: Vec<Vec<String>> = include_str!("fixtures/default-byte-diagnostic-cases.tsv")
        .trim_end()
        .split('\n')
        .map(|row| row.split('\t').map(str::to_string).collect())
        .collect();
    assert_eq!(rows.len(), 13);
    let mut session = PureSession::try_new().expect("initialize session");
    session.enable_browser_files();
    let utf8 = session.eval("isTRUE(l10n_info()[[\"UTF-8\"]])").stdout == "[1] TRUE\n";
    assert!(utf8, "the portable profile is a UTF-8 locale");
    for fields in &rows {
        assert_eq!(fields.len(), 6);
        let result = session.eval(&fields[1]);
        let message = match &result.typed {
            RValue::Error(message) => message.clone(),
            other => panic!("{}: expected an error, got {other:?}", fields[0]),
        };
        // The UTF-8 host column — the literal `\xNN` escape projection.
        let expected = decode_escaped(&fields[5]);
        assert!(
            message.contains(&expected) && !message.contains('\u{fffd}'),
            "{} host projection: {message:?}, expected substring {expected:?}",
            fields[0],
        );
        // The composed errbuf exactly — call attribution, LONGWARN wrap
        // discipline, truncation behavior, and traceback included.
        let probe = session.eval("paste(as.character(charToRaw(geterrmessage())),collapse=\"\")");
        let want = format!("[1] \"{}\"\n", fields[3]);
        assert_eq!(
            probe.stdout, want,
            "{} raw native buffer mismatch",
            fields[0]
        );
        let recovery = session.eval("1L+1L");
        assert_eq!(recovery.stdout, "[1] 2\n", "{} recovery", fields[0]);
    }
}
