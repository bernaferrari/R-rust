#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn dist_manhattan_and_vectorized_asdist_match_gnu() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"x <- matrix(c(0,1,5, 2,2,2), nrow=2, byrow=TRUE)
cat('euc',format(dist(x),digits=8),'\n')
cat('man',format(dist(x,'manhattan'),digits=8),'\n')
m <- matrix(c(0,1,2,1,0,3,2,3,0),3)
d <- as.dist(m)
cat('asdist',format(d,digits=8),'len',length(d),'size',attr(d,'Size'),'\n')
"#,
        )
        .expect("dist methods probe");
    assert_eq!(
        output,
        "euc 3.7416574 \nman 6 \nasdist 1 2 3 len 3 size 3 \n"
    );
}

#[test]
fn manhattan_accumulates_in_binary64_even_on_wide_sum_hosts() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
d <- rbind(c(0, 0, 0), c(2^53, 1, 1))
stopifnot(identical(as.numeric(dist(d, "manhattan")), 2^53))
"#,
        )
        .expect("distance.c rounds each addition to double");
}
