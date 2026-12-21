#![forbid(unsafe_code)]

#[test]
fn strsplit_only_inherits_names_from_the_input() {
    r_base::session::Session::try_new().expect("initialize session")
        .eval_script(
            r#"
x <- structure(c(one = "é:b", two = NA_character_), extra = 1L)
expected <- list(one = c("é", "b"), two = NA_character_)
stopifnot(identical(strsplit(x, ":"), expected),
          identical(strsplit(x, ":", fixed = TRUE), expected),
          identical(strsplit(x, ":", perl = TRUE), expected),
          identical(strsplit(setNames(character(), character()), ""),
                    setNames(list(), character())),
          is.null(names(strsplit("ab", c(separator = "a")))))
stopifnot(inherits(try(suppressWarnings(strsplit(character(), "[", perl = TRUE)), silent = TRUE), "try-error"))
            "#,
        )
        .unwrap();
}
