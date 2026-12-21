#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn installed_base_help_includes_prepared_date_time_documentation() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        x <- tools::Rd_db("base")
        stopifnot(length(x) == 446L, inherits(x$DateTimeClasses.Rd,"Rd"),
                  inherits(x$abbreviate.Rd, "Rd"), !anyDuplicated(names(x)))
        of <- textConnection("DThtml", "w")
        tools::Rd2HTML(x$DateTimeClasses.Rd, out = of, stages = "install")
        close(of)
        iLeap <- grep("leap seconds", DThtml)[[1L]]
        stopifnot(grepl("[0-9]+ days", DThtml[iLeap+1L]),
                  any(grepl("20[1-9][0-9]-01", DThtml[iLeap+2:4])))
    "#,
        )
        .unwrap();
}

#[test]
fn browser_archive_decodes_only_selected_records() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(include_str!("../src/assets/browser_rd.R"))
        .unwrap();
    session
        .eval_script(
            r#"
        docs <- list(a=structure("a",class="Rd"),b=structure("b",class="Rd"))
        x <- structure(c(lapply(docs, serialize, connection=NULL), list(bad=raw(1L))),
                       class="Rd_archive")
        stopifnot(identical(x[[1L]],docs$a), identical(x[["b"]],docs$b),
                  identical(x$a, docs$a), is.null(x$unknown),
                  identical(names(x[1:2]), names(docs)),
                  identical(as.list(x[1:2]),docs),
                  inherits(tryCatch(x$bad,error=identity), "error"))
            "#,
        )
        .unwrap();
}
