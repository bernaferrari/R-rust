#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn make_unique_reserves_future_names_and_advances_duplicate_counters() {
    Session::try_new().expect("initialize session").eval_script(r#"
        x <- c(one="a",two="a",three="a.1",four="a",five="a.1",six=NA_character_,seven=NA_character_,eight="NA")
        stopifnot(identical(make.unique(x),c("a","a.2","a.1","a.3","a.1.1",NA,"NA.1","NA")),
                  identical(make.unique(c("a","a","a1","a1","a","a11","a11"),sep=""),
                            c("a","a2","a1","a12","a3","a11","a111")),
                  identical(make.unique(c(NA_character_,"NA",NA_character_,"NA")), c(NA,"NA","NA.1","NA.2")),
                  identical(make.unique(c("a","a","aNA1"),sep=NA_character_), c("a","aNA2","aNA1")))
        nr <- 10000L
        xx <- make.unique(rep("z",nr))
        stopifnot(identical(xx[c(1L,2L,nr)], c("z","z.1","z.9999")))
    "#).unwrap();
}
