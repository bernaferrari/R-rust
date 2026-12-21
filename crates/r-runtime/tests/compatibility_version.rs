use r_runtime::embed::PureSession;

#[test]
fn public_version_and_serialization_use_the_pinned_oracle() {
    let mut session = PureSession::try_new().expect("initialize session");
    let output = session
        .eval_output(
            r#"
v <- R.Version()
stopifnot(identical(class(v), "list"), !is.object(v),
          identical(class(R.version), "simple.list"),
          identical(version, R.version), identical(unclass(R.version), v),
          identical(v$version.string, R.version.string),
          identical(v$platform, "rust-port"), identical(v$nickname, "Unsuffered Consequences"),
          identical(v[["svn rev"]], "90451"),
          getRversion() >= "4.7.0", as.character(getRversion()) == "4.7.0")
cat(rawToChar(serialize(NULL, NULL, ascii = TRUE, version = 3)))
"#,
        )
        .unwrap();
    assert!(output.starts_with("A\n3\n263936\n197888\n"), "{output:?}");
}
