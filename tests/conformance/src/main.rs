extern crate r_runtime;

use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;

fn main() {
    let path = match env::args_os().nth(1) {
        Some(arg) => PathBuf::from(arg),
        None => {
            eprintln!("usage: rport-conformance-runner <case-file>");
            std::process::exit(2);
        }
    };

    let code = match fs::read(&path) {
        Ok(code) => code,
        Err(err) => {
            eprintln!("failed to read case file {}: {}", path.display(), err);
            std::process::exit(2);
        }
    };

    // The pure-Rust Session owns parse/eval/print with no SEXP machinery —
    // the rport-c2v5f.11 runtime cutover. The conformance harness captures
    // Rscript with stdout and stderr redirected into one file, so emit the
    // session's chronological transcript rather than discarding stdout when
    // a later expression raises. eval_full_bytes preserves both that ordering
    // and raw-byte inline stdin streams (e.g. utf8-regex.R).
    let mut session = match r_runtime::value::session::Session::try_new() {
        Ok(session) => session,
        Err(error) => {
            eprintln!("failed to initialize R session: {error}");
            std::process::exit(2);
        }
    };
    session.enable_host_process_capabilities();
    let full = session.eval_full_bytes(&code);
    let failed = full.error.is_some();
    // Rscript's redirected transcript is a byte stream, not a Unicode
    // string. The byte lane preserves invalid native bytes in their exact
    // chronological position while `full.output` remains the lossy embedder
    // projection.
    let shutdown = session.run_exit_finalizers_full();
    let mut out = io::stdout().lock();
    let emitted = out
        .write_all(&full.output_bytes)
        .and_then(|()| out.write_all(&shutdown.output_bytes))
        .and_then(|()| out.flush());
    if let Err(error) = emitted {
        eprintln!("failed to write conformance output: {error}");
        std::process::exit(2);
    }
    if let Some(status) = full.quit_status {
        std::process::exit(status);
    }
    if failed {
        std::process::exit(1);
    }
}
