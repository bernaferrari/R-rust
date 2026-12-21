#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn parse_reports_token_position_and_numbered_source_without_requiring_srcrefs() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
messageOf <- function(x) tryCatch(x,error=conditionMessage)
stopifnot(identical(messageOf(str2lang("Model[no 4]")),
                    "<text>:1:10: unexpected numeric constant\n1: Model[no 4\n             ^"),
          identical(messageOf(parse(text="1 + )",srcfile="bad.R")),
                    "bad.R:1:5: unexpected ')'\n1: 1 + )\n        ^"),
          identical(messageOf(parse(text="1+",srcfile=NULL)),
                    "2:0: unexpected end of input\n1: 1+\n   ^"),
          identical(messageOf(parse(text=c("x","y","z xyz"),keep.source=TRUE)),
                    "<text>:3:3: unexpected symbol\n2: y\n3: z xyz\n     ^"),
          identical(messageOf(parse(text="\tx 123")),
                    "<text>:1:11: unexpected numeric constant\n1:         x 123\n              ^"),
          identical(messageOf(parse(text="{if(TRUE)\n3 2;")),
                    "<text>:2:3: unexpected numeric constant\n1: {if(TRUE)\n2: 3 2\n     ^"))
"#,
        )
        .unwrap();
}
