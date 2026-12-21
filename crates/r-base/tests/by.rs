#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn colmeans_data_frame_and_by_data_frame_print_like_gnu() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"X <- data.frame(a = 1:10)
colMeans(X)
g <- gl(2, 5)
by(X, g, colMeans)
b <- data.frame(ppg.id=1, predvol=2)
a <- b[b$ppg.id == 2, ]
z <- by(a, a['ppg.id'], function(x) data.frame(ppg.id=integer(), predVolSum=numeric()))
cat(length(z), paste(dim(z),collapse=','), typeof(z), paste(class(z),collapse=','), is.null(dimnames(z)[[1]]), paste(names(dimnames(z)),collapse=','), '\n')
cat('before\n')
z
cat('after\n')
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
            "0 0 logical by TRUE ppg.id \n",
            "before\n",
            "after\n",
        )
    );
}
