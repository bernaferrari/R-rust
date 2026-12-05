#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn model_frame_terms_predvars_and_call_tags_match_gnu() {
    let mut session = Session::new();
    let output = session
        .eval_script(
            r#"A <- warpbreaks
fm1 <- lm(breaks ~ wool*tension, data = A, model = TRUE)
fm2 <- lm(breaks ~ wool*tension, data = A, model = FALSE)
A$tension <- factor(warpbreaks$tension, levels = c('H','M','L'))
cat(identical(model.frame(fm1), model.frame(fm2)), identical(model.frame(fm1), model.frame(fm1, data=A)), identical(model.matrix(fm1), model.matrix(fm2)), '\n')
cl <- quote(ns(height, 3)); at <- list(knots=1, Boundary.knots=2, intercept=FALSE)
cl <- cl[1:2]; cl[names(at)] <- at
cat(paste(deparse(cl), collapse=' '), '|', paste(names(cl), collapse=','), '\n')
library(splines)
fm <- lm(weight ~ ns(height, 3), data = women)
m1 <- model.frame(fm)[1:3, ]
m2 <- model.frame(fm, data = women[1:3, ])
tt <- terms(fm)
e <- eval(tt)
cat(identical(as.vector(m1[, 2]), as.vector(m2[, 2])), identical(e, tt), paste(class(e), collapse=','), identical(attr(e,'predvars'), attr(tt,'predvars')), '\n')
"#,
        )
        .expect("model.frame probe");
    assert_eq!(
        output,
        concat!(
            "TRUE TRUE TRUE \n",
            "ns(height, knots = 1, Boundary.knots = 2, intercept = FALSE) | ,,knots,Boundary.knots,intercept \n",
            "TRUE TRUE terms,formula TRUE \n"
        )
    );
}
