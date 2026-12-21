#![forbid(unsafe_code)]
#![cfg(target_vendor = "apple")]

use r_base::session::Session;

#[test]
fn darwin_update_append_starts_at_eof_for_native_files_only() {
    for browser in [false, true] {
        let mut session = Session::try_new().expect("initialize session");
        if browser {
            r_core::vfile::enable_browser_files(&mut session.heap);
        }
        let offset = if browser { 0 } else { 5 };
        session
            .eval_script(&format!(
                r#"
p <- tempfile()
for (mode in c("a+","a+b")) {{
    for (lazy in c(FALSE,TRUE)) {{
        writeBin(as.raw(1:5),p)
        if (lazy) {{r <- file(p); open(r,mode)}} else r <- file(p,mode)
        stopifnot(identical(seek(r),{offset}),
                  identical(seek(r,rw="read"),{offset}),
                  identical(seek(r,rw="write"),5))
        close(r)
    }}
}}
invisible(unlink(p))
"#
            ))
            .unwrap();
    }
}
