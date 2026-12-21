#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn installed_empty_package_directories_exist_in_both_filesystems() {
    for browser in [false, true] {
        let mut session = Session::try_new().expect("initialize session");
        if browser {
            r_core::vfile::enable_browser_files(&mut session.heap);
        }
        let result = session.eval_script(r#"
for (pkg in c("utils", "stats")) {
    doc <- system.file("doc", package = pkg, mustWork = TRUE)
    stopifnot(dir.exists(doc), file.exists(doc), !length(list.files(doc)),
              "doc" %in% list.files(system.file(package = pkg)),
              identical(system.file("doc", "nothing.R", package = pkg), ""))
}
msg <- tryCatch(tools:::find_vignette_product("Sweeeeeave",
                engine = tools::vignetteEngine("Sweave"), dir = system.file("doc", package = "utils")),
                error = conditionMessage)
stopifnot(grepl("Sweeeeeave.pdf", msg, fixed = TRUE), grepl("Sweeeeeave.html", msg, fixed = TRUE))
cat("installed documentation checked\n")
"#).unwrap();
        assert_eq!(result, "installed documentation checked\n");
    }
}
