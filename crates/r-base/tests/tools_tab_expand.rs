#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn tab_expand_preserves_utf8_and_resets_columns_at_newlines() {
    Session::try_new().expect("initialize session").eval_script(r#"
        stopifnot(identical(tools:::tabExpand("a\tb\n\tX"),"a       b\n        X"),
                  identical(tools:::tabExpand("é\tx"),"é       x"),
                  identical(tools:::tabExpand(NA_character_), "NA"),
                  identical(tools:::tabExpand(structure("a\tx", srcref=c(NA,NA,NA,NA,5L))), "a   x"),
                  identical(.Call(tools:::C_doTabExpand, c("a\tb","c\td","x\n\ty"), c(0L,5L,7L)),
                            c("a       b","c  d","x\n        y")))
    "#).unwrap();
}
