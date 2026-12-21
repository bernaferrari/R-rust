use r_runtime::embed::PureSession;

/// GNU parses the empty brace block as the bare one-element call — no
/// NIL argument cell — exactly as gram.y arranges, as.list length,
/// subscript bounds, deparse shape and NULL evaluation all matching
/// the oracle byte-for-byte.
#[test]
fn empty_brace_block_shape_matches_gnu() {
    let mut session = PureSession::try_new().expect("initialize session");
    let script = r#"cat(length(as.list(quote({}))), "\n")
cat(length(as.list(quote({1}))), "\n")
cat(tryCatch(typeof(quote({})[[2]]), error=function(x) paste("ERR", conditionMessage(x))), "\n")
cat(is.null(eval(quote({}))), "\n")
cat(paste(deparse(quote({}), control="all"), collapse="|"), "\n")
cat(paste(deparse(quote({}), control=NULL), collapse="|"), "\n")
cat(paste(deparse(quote(c(`a b` = 1, b = 2)), control="all"), collapse="|"), "\n")
cat(length(as.list(quote({1; 2}))), "\n")
"#;
    let output = session.eval_output(script).unwrap();
    assert_eq!(
        output,
        "1 \n\
         2 \n\
         ERR subscript out of bounds \n\
         TRUE \n\
         quote({|}) \n\
         {|} \n\
         quote(c(`a b` = 1, b = 2)) \n\
         3 \n"
    );
}
