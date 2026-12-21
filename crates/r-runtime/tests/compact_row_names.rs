use r_runtime::embed::PureSession;

/// Baked datasets carry GNU's compact row.names two-element form — the
/// frame shape logic decoding the count from the pair's absolute
/// value exactly as the oracle arranges, nrow/ncol/dim/subsetting all
/// answering the full row count rather than the pair length.
#[test]
fn compact_row_names_decode_matches_gnu() {
    let mut session = PureSession::try_new().expect("initialize session");
    let script = r#"cat(nrow(DNase), ncol(DNase), "\n")
cat(paste(dim(DNase), collapse=","), "\n")
cat(nrow(DNase[DNase$Run == 1,]), "\n")
cat(length(row.names(DNase)), "\n")
cat(paste(row.names(DNase)[1:3], collapse=","), "\n")
cat(paste(rownames(DNase)[1:2], collapse=","), "\n")
xy <- sortedXyData(quote(log(conc)), quote(density), DNase[DNase$Run == 1,])
cat(paste(dim(xy), collapse=","), "\n")
cat(paste(names(xy), collapse=","), "\n")
"#;
    let output = session.eval_output(script).unwrap();
    assert_eq!(
        output,
        "176 3 \n\
         176,3 \n\
         16 \n\
         176 \n\
         1,2,3 \n\
         1,2 \n\
         8,2 \n\
         x,y \n"
    );
}
