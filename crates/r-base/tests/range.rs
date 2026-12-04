#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn range_preserves_date_class() {
    let mut session = Session::new();
    let output = session
        .eval_script(
            "z <- range(as.Date(c(\"2007-11-06\", NA)), na.rm = TRUE)\ncat(class(z), \"\\n\")\nz\n",
        )
        .expect("Date range probe");
    assert_eq!(
        output,
        "Date \n[1] \"2007-11-06\" \"2007-11-06\"\n"
    );
}
