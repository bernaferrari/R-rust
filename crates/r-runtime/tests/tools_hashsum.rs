use r_runtime::embed::PureSession;

/// tools' registered hash routines exactly as GNU — the raw-buffer branch
/// hashing in memory, the file path answering NA for unreadable paths,
/// hex lowercase exactly as the C streams arrange.
#[test]
fn md5sum_sha256sum_match_gnu_exactly() {
    let mut session = PureSession::try_new().expect("initialize session");
    let script = r#"cat(tools::md5sum(bytes=charToRaw("abc")), "\n")
cat(tools::md5sum(bytes=charToRaw("")), "\n")
cat(tools::sha256sum(bytes=charToRaw("abc")), "\n")
f <- tempfile(); writeLines("hello world", f)
cat(tools::md5sum(f), "\n")
cat(tools::sha256sum(f), "\n")
both <- tools::md5sum(c(f, "/nonexistent/path/xyz"))
cat(is.na(both[2]), "\n")
cat(tryCatch(tools::md5sum(f, bytes=charToRaw("x")), error=conditionMessage), "\n")
cat(tryCatch(tools::md5sum(bytes="notraw"), error=conditionMessage), "\n")
cat(tryCatch(tools::md5sum(bytes=charToRaw("x"), files=f), error=conditionMessage), "\n")
"#;
    let output = session.eval_output(script).unwrap();
    assert_eq!(
        output,
        "900150983cd24fb0d6963f7d28e17f72 \n\
         d41d8cd98f00b204e9800998ecf8427e \n\
         ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad \n\
         6f5902ac237024bdd0c176cb93063dc4 \n\
         a948904f2f0f479b8f8197694b30184b0d2ed1c1cd2a1ec0fb85d299a192a447 \n\
         TRUE \n\
         'files' and 'bytes' are mutually exclusive \n\
         'bytes' must be a raw vector \n\
         'files' and 'bytes' are mutually exclusive \n"
    );
}
