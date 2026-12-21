#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn model_frame_terms_predvars_and_call_tags_match_gnu() {
    let mut session = Session::try_new().expect("initialize session");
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

#[test]
fn response_names_supply_missing_model_frame_rows() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
x <- 1:10
y <- setNames(c(4,6,5,7,7,2,5,7,5,5),letters[1:10])
ym <- cbind(y, 10-y)
fit <- glm(ym ~ x, binomial)
weighted <- glm(y/10 ~ x, binomial, weights=rep(10,10))
stopifnot(identical(names(resid(fit)), names(y)),
          identical(names(resid(weighted)), names(y)),
          identical(rownames(fit$model), names(y)),
          identical(rownames(model.frame(ym ~ x)), names(y)),
          identical(rownames(model.frame(y ~ x)), names(y)),
          identical(rownames(model.frame(~ y)), as.character(x)),
          identical(rownames(lm(ym ~ x, data=list(x=x))$model), names(y)))
rows <- LETTERS[1:10]
df <- data.frame(x=x, row.names=rows)
stopifnot(identical(rownames(model.frame(ym ~ x, data=df)), rows),
          identical(rownames(glm(ym ~ x, binomial, data=df)$model), rows),
          identical(rownames(model.frame(ym ~ x, data=data.frame(x=x))), as.character(x)),
          identical(rownames(model.frame(ym ~ x, subset=x>5)), names(y)[6:10]))
"#,
        )
        .expect("response names supply missing model frame rows");
}

#[test]
fn glm_stores_factor_levels_for_character_prediction_data() {
    Session::try_new().expect("initialize session")
        .eval_script(
            r#"
worms <- data.frame(sex=gl(2,6), Dose=factor(rep(2^(0:5),2)),
                    deaths=c(1,4,9,13,18,20,0,2,6,10,12,16))
worms$doselin <- unclass(worms$Dose)
worms.glm <- glm(cbind(deaths, (20-deaths)) ~ sex+ doselin,
                 data=worms, family=binomial)
stopifnot(identical(worms.glm$xlevels, list(sex=c("1","2"))))
p <- predict(worms.glm, newdata=data.frame(sex="1",doselin=6))
q <- predict(worms.glm,newdata=data.frame(sex=factor("1",levels=c("1","2")),doselin=6))
stopifnot(identical(p,q),is.finite(p),inherits(try(predict(worms.glm,newdata=data.frame(sex="3",doselin=6)),silent=TRUE),"try-error"))
"#,
        )
        .expect("glm stores factor levels for character prediction data");
}
