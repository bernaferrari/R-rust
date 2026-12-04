#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn colmeans_data_frame_and_by_data_frame_print_like_gnu() {
    let mut session = Session::new();
    let output = session
        .eval_script(
            r#"X <- data.frame(a = 1:10)
colMeans(X)
g <- gl(2, 5)
by(X, g, colMeans)
"#,
        )
        .expect("by data-frame probe");
    assert_eq!(
        output,
        concat!(
            "  a \n",
            "5.5 \n",
            "g: 1\n",
            "[1] 3\n",
            "------------------------------------------------------------ \n",
            "g: 2\n",
            "[1] 8\n",
        )
    );
}
