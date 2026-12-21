#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn help_searches_the_installed_indexes_of_loaded_namespaces() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
ns <- loadedNamespaces()
stopifnot(identical(basename(find.package(ns)), ns))
topics <- c("TRUE", "FALSE", "NULL", "NA", "Inf", "NaN",
            "NA_integer_", "NA_real_", "NA_complex_", "NA_character_")
pages <- c("logical", "logical", "NULL", "NA", "is.finite", "is.finite", rep("NA", 3))
for (i in seq_along(topics)) {
    topic <- topics[i]
    a <- eval(parse(text = paste0("?", topic)))
    b <- eval(parse(text = paste0("help(", topic, ")")))
    # Literal NA_character_ is missing, unlike the string "NA_character_".
    expected <- if (topic == "NA_character_") character() else pages[i]
    stopifnot(inherits(a, "help_files_with_topic"), inherits(b, "help_files_with_topic"),
              identical(basename(a), expected), identical(basename(b), expected))
}
stopifnot(identical(basename(help("lm", package = "stats")), "lm"),
          identical(basename(help("mean", package = "base")), "mean"),
          identical(basename(help("help", package = "utils")), "help"),
          length(help("nonexistent.rport.topic")) == 0L)
"#,
        )
        .expect("GNU help paths and reserved words");
}
