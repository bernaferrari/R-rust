#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn primitive_alias_methods_dispatch_through_the_shared_method_table() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"setClass('foo', representation(x='numeric', y='numeric'))
xx <- new('foo', x=1, y=2)
g <- getGeneric('as.double')
ff <- args(g)
body(ff) <- 'testit'
setMethod('as.double','foo',ff)
cat('asdouble|', getGeneric('as.double')(xx), '|\n', sep='')
"#,
        )
        .expect("as.double primitive alias dispatch");
    assert_eq!(output, "asdouble|testit|\n");
}
