#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn tukey_hsd_uses_complete_model_frame_rows() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"br <- warpbreaks
br[br$tension == 'M', 'breaks'] <- NA
fit <- aov(breaks ~ wool + tension, data = br, na.action = na.exclude)
z <- TukeyHSD(fit, 'tension', ordered = TRUE)
cat(paste(rownames(z$tension), collapse='|'), nrow(z$tension), !any(is.na(z$tension)), '\n')
cat(round(z$tension[1,'diff'], 5), round(z$tension[1,'lwr'], 5), round(z$tension[1,'upr'], 5), '\n')
"#,
        )
        .expect("TukeyHSD probe");
    assert_eq!(output, "L-H 1 TRUE \n14.72222 6.64238 22.80206 \n");
}
