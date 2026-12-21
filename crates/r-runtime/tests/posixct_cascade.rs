use r_runtime::embed::PureSession;

/// GNU's as.POSIXct character cascade exactly — the six tryFormats
/// reading datetimes with and without seconds, slash separators, and
/// date-only input identically, difftime arithmetic answering the
/// automatic day units, and unparseable input erroring exactly as the
/// oracle arranges.
#[test]
fn posixct_character_cascade_matches_gnu() {
    let mut session = PureSession::try_new().expect("initialize session");
    let script = r#"cat(as.numeric(as.POSIXct("2024-01-02 12:00", tz="UTC")), "\n")
cat(as.numeric(as.POSIXct("2024-01-02 12:00:30", tz="UTC")), "\n")
cat(as.numeric(as.POSIXct("2024/01/02 12:00", tz="UTC")), "\n")
cat(as.numeric(as.POSIXct("2024/01/02 12:00:30", tz="UTC")), "\n")
cat(as.numeric(as.POSIXct("2024-01-02", tz="UTC")), "\n")
cat(as.numeric(as.POSIXct("2024/01/02", tz="UTC")), "\n")
d <- as.POSIXct("2024-01-02 12:00", tz="UTC") - as.POSIXct("2024-01-01 06:00", tz="UTC")
cat(as.numeric(d), units(d), "\n")
cat(tryCatch(as.POSIXct("not a date", tz="UTC"), error=function(x) paste("ERR", conditionMessage(x))), "\n")
"#;
    let output = session.eval_output(script).unwrap();
    assert_eq!(
        output,
        "1704196800 \n\
         1704196830 \n\
         1704196800 \n\
         1704196830 \n\
         1704153600 \n\
         1704153600 \n\
         1.25 days \n\
         ERR character string is not in a standard unambiguous format \n"
    );
}
