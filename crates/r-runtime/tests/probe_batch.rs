// Batch-probe conformance cases through the sweep pipeline — the epic's
// frozen failure list measured against the current tree in one pass.
#[path = "../../../tests/conformance/oracle.rs"]
mod oracle;

#[test]
fn probe_batch() {
    let cases: Vec<String> = std::env::var("PROBE_CASES")
        .unwrap_or_default()
        .split(',')
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .collect();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/conformance");
    let mut report = String::new();
    let mut all_match = true;
    for case in &cases {
        let source = match std::fs::read_to_string(root.join(format!("cases/{case}.R"))) {
            Ok(s) => s,
            Err(_) => {
                report.push_str(&format!("{case}: NOFILE\n"));
                all_match = false;
                continue;
            }
        };
        let golden =
            oracle::read_golden(&root, case).unwrap_or_else(|e| panic!("golden for {case}: {e}"));
        let source2 = source.clone();
        let golden2 = golden.clone();
        let outcome = std::panic::catch_unwind(move || {
            let mut session =
                r_runtime::value::session::Session::try_new().expect("initialize session");
            session.eval_script(&source2).map(|o| (o, golden2))
        });
        let verdict = match outcome {
            Ok(Ok((output, want))) => {
                if oracle::normalize(&output) == oracle::normalize(&want) {
                    "MATCH"
                } else {
                    "DIFF"
                }
            }
            Ok(Err(_)) => "ERROR",
            Err(_) => "PANIC",
        };
        report.push_str(&format!("{case}: {verdict}\n"));
        all_match &= verdict == "MATCH";
    }
    std::fs::write("/tmp/probe_batch.txt", &report).unwrap();
    assert!(all_match, "{report}");
}
