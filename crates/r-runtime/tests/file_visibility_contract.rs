// GNU's visibility lattice for two file primitives:
//   * file.copy returns its logical answer visibly (do_filecopy, eval 11).
//   * setwd returns the *prior* working directory invisibly (do_setwd,
//     eval 111 -> PRIMPRINT 1; man page: "returns the current directory
//     before the change, invisibly").
use r_runtime::embed::PureSession;

#[test]
fn file_copy_is_visible_and_setwd_is_invisible_with_the_prior_directory() {
    let mut session = PureSession::new();
    let out = session
        .eval_output(
            r#"
        d <- tempfile(); dir.create(d)
        f <- tempfile(); g <- tempfile()
        writeLines("x", f)
        copy <- withVisible(file.copy(f, g))
        stopifnot(copy$visible, identical(copy$value, TRUE))
        prior <- getwd()
        w <- withVisible(setwd(d))
        stopifnot(!w$visible, identical(w$value, prior), identical(getwd(), normalizePath(d)))
        back <- withVisible(setwd(prior))
        stopifnot(!back$visible, identical(back$value, normalizePath(d)))
        TRUE
    "#,
        )
        .unwrap();
    assert_eq!(out.trim(), "[1] TRUE");
}
