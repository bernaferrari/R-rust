#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn complex_group_primitives_match_the_z_formal_like_gnu() {
    let mut session = Session::new();
    let output = session
        .eval_script("try(Arg(zZ=NULL),silent=TRUE); cat(geterrmessage())\n")
        .expect("Arg matching probe");
    assert_eq!(
        output,
        "Error in Arg(zZ = NULL) : unused argument (zZ = NULL)\n"
    );
}
