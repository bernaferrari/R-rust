#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn c_locale_reports_all_numeric_and_monetary_fields() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
stopifnot(identical(Sys.setlocale("LC_MONETARY","C"),"C"))
invisible(Sys.setlocale("LC_NUMERIC","C"))
keys <- c("decimal_point","thousands_sep","grouping","int_curr_symbol","currency_symbol",
          "mon_decimal_point","mon_thousands_sep","mon_grouping","positive_sign","negative_sign",
          "int_frac_digits","frac_digits","p_cs_precedes","p_sep_by_space","n_cs_precedes",
          "n_sep_by_space","p_sign_posn","n_sign_posn")
stopifnot(identical(names(Sys.localeconv()), keys),
          identical(unname(Sys.localeconv()), c(".", rep("",9), rep("127",8))))
"#,
        )
        .unwrap();
}

#[test]
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
fn native_monetary_categories_are_independent_and_session_owned() {
    let mut first = Session::try_new().expect("initialize session");
    let mut second = Session::try_new().expect("initialize session");
    second
        .eval_script(r#"invisible(Sys.setlocale("LC_MONETARY","C"))"#)
        .unwrap();
    first
        .eval_script(
            r#"
invisible(Sys.setlocale("LC_NUMERIC","C"))
old <- Sys.getlocale("LC_CTYPE")
stopifnot(identical(Sys.setlocale("LC_MONETARY","en_US.UTF-8"),"en_US.UTF-8"),
          identical(Sys.getlocale("LC_MONETARY"),"en_US.UTF-8"),
          identical(Sys.getlocale("LC_CTYPE"),old),
          identical(Sys.getlocale("LC_NUMERIC"),"C"))
usd <- c(".","","","USD ","$",".",",",intToUtf8(3L),"","-","2","2","1","0","1","0","1","1")
stopifnot(identical(unname(Sys.localeconv()),usd))
invisible(Sys.setlocale("LC_COLLATE","C"))
stopifnot(identical(unname(Sys.localeconv()),usd))
w <- tryCatch(Sys.setlocale("LC_MONETARY","rport_zz.invalid"),warning=conditionMessage)
stopifnot(identical(w,'OS reports request to set locale to "rport_zz.invalid" cannot be honored'),
          identical(suppressWarnings(Sys.setlocale("LC_MONETARY","rport_zz.invalid")),""),
          identical(unname(Sys.localeconv()),usd))
invisible(suppressWarnings(Sys.setlocale("LC_NUMERIC","en_US.UTF-8")))
stopifnot(identical(unname(Sys.localeconv())[1:3],c(".",",",intToUtf8(3L))))
invisible(Sys.setlocale("LC_ALL","C"))
stopifnot(identical(Sys.getlocale("LC_MONETARY"), "C"),
          identical(Sys.getlocale("LC_NUMERIC"), "en_US.UTF-8"))
invisible(Sys.setlocale("LC_NUMERIC","C"))
invisible(Sys.setenv(LC_ALL="C",LC_MONETARY="en_US.UTF-8",LANG="C"))
stopifnot(identical(Sys.setlocale("LC_MONETARY",""),"C"))
invisible(Sys.unsetenv("LC_ALL"))
stopifnot(identical(Sys.setlocale("LC_MONETARY",""),"en_US.UTF-8"),
          identical(unname(Sys.localeconv()),usd))
invisible(Sys.unsetenv("LC_MONETARY"))
stopifnot(identical(Sys.setlocale("LC_MONETARY",""),"C"))

invisible(Sys.setlocale("LC_MONETARY","en_US.UTF-8"))
"#,
        )
        .unwrap();
    second
        .eval_script(
            r#"stopifnot(identical(Sys.getlocale("LC_MONETARY"),"C"),
    identical(unname(Sys.localeconv()[5]),""))"#,
        )
        .unwrap();
}

#[test]
#[cfg(any(target_arch = "wasm32", target_os = "android"))]
fn portable_sessions_keep_utf8_and_c_formatting() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        stopifnot(l10n_info()[["UTF-8"]], identical(Sys.getlocale("LC_MONETARY"),"C"),
                  identical(suppressWarnings(Sys.setlocale("LC_MONETARY","en_US.UTF-8")),""),
                  identical(unname(Sys.localeconv()[5]),""))
        "#,
        )
        .unwrap();
}
