#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn attachment_attributes_follow_gnu_order() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
stopifnot(is.null(attributes(globalenv())), is.null(attributes(.BaseNamespaceEnv)),
          is.null(attributes(baseenv())), is.null(attributes(emptyenv())),
          identical(capture.output(print(globalenv())), "<environment: R_GlobalEnv>"),
          identical(capture.output(print(.BaseNamespaceEnv)), "<environment: namespace:base>"))
for(pkg in c("stats","graphics","utils","grDevices","methods","datasets")) {
    label <- paste0("package:",pkg)
    e <- as.environment(label)
    a <- attributes(e)
    stopifnot(identical(names(a), c("name","path")), identical(a$name,label),
              identical(basename(a$path),pkg), identical(environmentName(e),label))
    lines <- capture.output(print(e))
    stopifnot(identical(lines, c(paste0("<environment: ",label,">"),
                               'attr(,"name")', paste0('[1] "',label,'"'),
                               'attr(,"path")', paste0('[1] "',a$path,'"'))))
}
            "#,
        )
        .unwrap();
}
