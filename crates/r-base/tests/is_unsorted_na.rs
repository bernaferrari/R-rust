#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn length_one_is_sorted_and_na_dominates_longer_results_like_gnu() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"for (x in list(NA, c(NA,NA), c(1,NA), c(NA,1), 1, numeric(0), c(NA,1,2), c(2,1,NA))) {
 cat('case',paste(deparse(x),collapse=' '), 'default',deparse(is.unsorted(x)), 'narm',deparse(is.unsorted(x,na.rm=TRUE)), 'strict',deparse(is.unsorted(x,strictly=TRUE)),'\n')
}
"#,
        )
        .expect("is.unsorted NA lattice");
    assert_eq!(
        output,
        concat!(
            "case NA default FALSE narm FALSE strict FALSE \n",
            "case c(NA, NA) default NA narm FALSE strict NA \n",
            "case c(1, NA) default NA narm FALSE strict NA \n",
            "case c(NA, 1) default NA narm FALSE strict NA \n",
            "case 1 default FALSE narm FALSE strict FALSE \n",
            "case numeric(0) default FALSE narm FALSE strict FALSE \n",
            "case c(NA, 1, 2) default NA narm FALSE strict NA \n",
            "case c(2, 1, NA) default NA narm TRUE strict NA \n",
        )
    );
}
