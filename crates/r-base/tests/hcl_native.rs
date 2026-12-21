#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn hcl_uses_the_registered_routine_and_recycles_alpha() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
stopifnot(identical(hcl(), "#FFC5D0"),
          identical(hcl(0,alpha=NULL),hcl()),
          identical(hcl(c(0,10,20),alpha=c(.2,0,1,NA)),
                    c("#FFC5D033","#FEC7C900","#FCC8C1FF","#FFC5D0FF")),
          identical(hcl(0,alpha=Inf), "#FFC5D0FF"),
          identical(.Call(grDevices:::C_hcl,0,35,85,.5,TRUE), "#FFC5D080"))
h <- c(0,90,200)
stopifnot(identical(hcl(h,180,50,.8,FALSE),rep(NA_character_,3)),
          identical(hcl(h,180,50,.8,TRUE),c("#FF005ECC","#768400CC","#00B0C7CC")),
          identical(hcl(h,180,50,fixup=NA), hcl(h,180,50)),
          all(is.na(hcl(c(NA,Inf,NaN),alpha=2))))
"##,
        )
        .unwrap();
}

#[test]
fn hcl_validates_all_channels_and_preserves_empty_inputs() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
for (v in list(hcl(NULL),hcl(numeric()),hcl(c=numeric()),hcl(l=NULL),hcl(alpha=numeric())))
    stopifnot(identical(v,character()))
invalid <- function(...) identical(tryCatch(hcl(...),error=conditionMessage),"invalid hcl color")
stopifnot(invalid(c=-1),invalid(l=-1),invalid(l=101),invalid(alpha=-1),invalid(alpha=2))
seen <- NULL
v <- withCallingHandlers(hcl(c("0","x","60"), alpha=.5),warning=function(w){
    gc(); seen <<- conditionMessage(w); invokeRestart("muffleWarning")
})
stopifnot(identical(seen,"NAs introduced by coercion"),identical(v,c("#FFC5D080",NA,"#EAD1AB80")))
"##,
        )
        .unwrap();
}
