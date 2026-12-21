use super::with_conn;
use crate::session::Session;
use std::io::BufWriter;

#[test]
fn buffered_stream_failure_is_reported_at_write_or_close() {
    let mut session = Session::try_new().expect("initialize session");
    for size in [1, 8192] {
        let con = session.eval_value("con <- file('', 'w+')").unwrap();
        // A read-only handle supplies a deterministic write failure,
        // including on hosts that don't have a full device.
        let read_only =
            std::fs::File::open(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml")).unwrap();
        with_conn(&session.heap, con, |state| {
            state.device = Some(BufWriter::with_capacity(4096, read_only))
        })
        .unwrap();
        let observed=session.eval_script(&format!(r#"
            tryCatch({{
                writeLines(strrep('x', {size}), con)
                close(con)
            }}, warning=function(w) cat('warning',startsWith(conditionMessage(w),'Problem closing connection')),
                error=function(e) cat('error',startsWith(conditionMessage(e),'Error writing to connection')))
        "#)).unwrap();
        assert_eq!(
            observed,
            if size == 1 {
                "warning TRUE"
            } else {
                "error TRUE"
            }
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn full_device_distinguishes_small_and_large_table_writes() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"
        for(n in c(1L, 10000L)){
            tryCatch(write.table(data.frame(x=seq_len(n)), file="/dev/full"),
                     warning=function(w)cat(conditionMessage(w),"\n",sep=""),
                     error=function(e)cat(conditionMessage(e),"\n",sep=""))
        }
    "#,
        )
        .unwrap();
    assert_eq!(
        output,
        concat!(
            "Problem closing connection:  No space left on device\n",
            "Error writing to connection:  No space left on device\n"
        )
    );
}
