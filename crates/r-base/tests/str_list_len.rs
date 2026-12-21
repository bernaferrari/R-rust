#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn str_data_frame_honors_list_len_in_every_strict_width_mode() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"dm <- as.data.frame(matrix(1:1000, nrow=5, ncol=200))
calls <- list(
  quote(str(dm, list.len=7)),
  quote(str(dm, list.len=7, digits=10, width=88, strict.width='no')),
  quote(str(dm, list.len=7, digits=10, width=88, strict.width='cut'))
)
ee <- lapply(calls, function(cl) capture.output(eval(cl)))
cat('lengths', paste(sapply(ee, length), collapse=','), '\n')
cat('head', ee[[1]][1], '\n')
cat('tail', ee[[1]][length(ee[[1]])], '\n')
"#,
        )
        .expect("str list.len probe");
    assert_eq!(
        output,
        "lengths 9,9,9 \nhead 'data.frame':\t5 obs. of  200 variables: \ntail   [list output truncated] \n"
    );
}
