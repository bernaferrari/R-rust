#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn is_primitive_follows_gnu_baseenv_classification() {
    let mut session = Session::new();
    let output = session
        .eval_script(
            r#"cat('classify|', is.primitive(sum), '|', is.primitive(eval), '|', is.primitive(match), '|', is.primitive(`<-`), '|\n', sep='')
entries <- c('.Call.graphics','.isMethodsDispatchOn','Exec','Tailcall','lazyLoadDBfetch')
cat('presence|', paste(vapply(entries, function(n) exists(n, baseenv(), inherits=FALSE), logical(1)), collapse=','), '|\n', sep='')
cat('exec|', Exec(quote(1+2), baseenv()), '|', Tailcall(sum,1,2), '|\n', sep='')
"#,
        )
        .expect("primitive audit");
    assert_eq!(
        output,
        "classify|TRUE|FALSE|FALSE|TRUE|\npresence|TRUE,TRUE,TRUE,TRUE,TRUE|\nexec|3|3|\n"
    );
}
