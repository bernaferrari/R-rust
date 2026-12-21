#![forbid(unsafe_code)]
use r_base::session::Session;
use r_graphics_engine::DrawOperation;

#[test]
fn quoted_labels_are_typeset_without_reevaluation() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r##"
dd <- list(x = -4:4, w = 1/(1+(-4:4)^2))
plot(w ~ x, data=dd, type="h", xlab=quote(x[j]), ylab=quote(y[j]))
counter <- 0L
plot(1:5, main=expression(alpha^2), xlab={counter <<- counter+1L;gc();quote(x[j])},
     ylab=quote(y[k]), sub=quote(frac(a,b)))
stopifnot(counter==1L)
"##,
        )
        .unwrap();
    let scene = session.heap.graphics.scene();
    for (glyph, angle) in [("j", 0.), ("k", 90.), ("α", 0.), ("a", 0.), ("b", 0.)] {
        assert!(scene.operations().iter().any(|op| matches!(op,DrawOperation::Text{text,params,..} if text==glyph && params.text_angle==angle)),"missing {glyph}");
    }
}
