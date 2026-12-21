use r_runtime::embed::PureSession;

/// GNU synthesizes data.frame column labels through colnames exactly as
/// the frame arrangement arranges — the names attribute answers when no
/// dimnames attribute exists, while plain unclassed lists and bare
/// matrices still read NULL.
#[test]
fn colnames_reads_dataframe_names_exactly_as_gnu() {
    let mut session = PureSession::try_new().expect("initialize session");
    let script = r#"d <- data.frame(a=1:3, b=4:6, c=7:9)
print(colnames(d))
print(colnames(d[, -1]))
print(colnames(list(a=1, b=2)))
print(colnames(matrix(1:4, 2, 2)))
print(colnames(data.frame()))
print(rownames(d))
"#;
    let output = session.eval_output(script).unwrap();
    assert_eq!(
        output,
        "[1] \"a\" \"b\" \"c\"\n\
         [1] \"b\" \"c\"\n\
         NULL\n\
         NULL\n\
         character(0)\n\
         [1] \"1\" \"2\" \"3\"\n"
    );
}
