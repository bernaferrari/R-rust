#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn list_matrix_truncates_before_escaping_and_uses_named_row_width() {
    Session::try_new().expect("initialize session").eval_script(r#"
cell <- function(x) capture.output(print(as.matrix(list(a=x))))[2]
prefix <- strrep("x",99)
stopifnot(identical(cell(prefix), paste0('a "',prefix,'"')),
          identical(cell(strrep("x",100)),paste0('a "',prefix,'" [truncated]')),
          identical(cell(paste(1:5000,collapse="+")),paste0('a "',paste(1:36,collapse="+"),'+" [truncated]')),
          identical(cell(NA_character_), 'a "NA"'),
          identical(cell('a"bc'),'a "a"bc"'))
if (l10n_info()[["UTF-8"]]) {
    stopifnot(identical(cell(strrep("ü",50)), paste0('a "',strrep("ü",49),'" [truncated]')))
}
stopifnot(identical(capture.output(print(as.matrix(list(a=1:2,bcd=TRUE,c=NA_character_)))),
          c("    [,1]     ","a   integer,2","bcd TRUE     ",'c   "NA"     ')))
"#).unwrap();
}

#[test]
fn byte_encoded_scalar_cells_fail_at_translation_but_vector_labels_print() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
x <- rawToChar(as.raw(255))
Encoding(x) <- "bytes"
e <- tryCatch(print(matrix(list(x),1), max=0), error=identity)
stopifnot(identical(conditionMessage(e),'translating strings with "bytes" encoding is not allowed'),
          identical(conditionCall(e),quote(print.default(matrix(list(x),1),max=0))))
out <- capture.output(print(matrix(list(c(x,x)),1)))
stopifnot(identical(out[2], "[1,] character,2"))
"#,
        )
        .unwrap();
}
