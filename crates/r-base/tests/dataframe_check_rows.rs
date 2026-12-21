#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn data_frame_check_rows_merges_component_row_names_like_gnu() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"dfA <- data.frame(A=1:2, B=3:4, row.names=letters[1:2])
show <- function(label, expr) {
  z <- tryCatch({x <- expr; paste('ok', paste(row.names(x), collapse=','), paste(names(x), collapse=','))}, error=function(e) paste('err', conditionMessage(e)))
  cat(label, z, '\n')
}
show('reversed', data.frame(dfA, dfA[2:1,], check.rows=TRUE))
show('same', data.frame(dfA, dfA, check.rows=TRUE))
show('nocheck-reversed', data.frame(dfA, dfA[2:1,], check.rows=FALSE))
show('auto-then-letter', data.frame(data.frame(x=1:2), dfA, check.rows=TRUE))
show('letter-then-auto', data.frame(dfA, data.frame(x=1:2), check.rows=TRUE))
show('explicit-null', data.frame(dfA, dfA[2:1,], row.names=NULL, check.rows=TRUE))
show('explicit-rn', data.frame(dfA, dfA[2:1,], row.names=c('u','v'), check.rows=TRUE))
"#,
        )
        .expect("data.frame check.rows probe");
    assert_eq!(
        output,
        concat!(
            "reversed err mismatch of row names in arguments of 'data.frame', item 2 \n",
            "same ok a,b A,B,A.1,B.1 \n",
            "nocheck-reversed ok a,b A,B,A.1,B.1 \n",
            "auto-then-letter ok a,b x,A,B \n",
            "letter-then-auto ok a,b A,B,x \n",
            "explicit-null ok 1,2 A,B,A.1,B.1 \n",
            "explicit-rn ok u,v A,B,A.1,B.1 \n",
        )
    );
}
