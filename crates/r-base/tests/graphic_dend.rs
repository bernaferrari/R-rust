#![forbid(unsafe_code)]
use r_base::session::Session;
use r_graphics_engine::DrawOperation;

#[test]
fn dendrogram_scales_labels_and_draws_branches_without_recursing() {
    let mut s = Session::try_new().expect("initialize session");
    s.eval_script(
        r#"
pdf(NULL)
m <- cbind(c(-1L,-3L,1L),c(-2L,-4L,2L))
h <- c(1,2,3)
plot.new()
invisible(graphics:::plotHclust(3L,m,h,1:4,.1,letters[1:4]))
stopifnot(identical(round(par("usr"),8), c(0.88,4.12,0.60452876,3.09213351)))
"#,
    )
    .unwrap();
    let ops = s.heap.graphics.scene().operations();
    assert!(
        ops.iter()
            .any(|op| matches!(op,DrawOperation::Path(p) if p.commands.len()==12))
    );
    assert_eq!(
        ops.iter()
            .filter(|op| matches!(op,DrawOperation::Text{params,..} if params.text_angle==90.))
            .count(),
        4
    );
    s.eval_script(
        r#"
m[1,1] <- 1L
msg <- tryCatch(graphics:::plotHclust(3L,m,h,1:4,.1,letters[1:4]), error=conditionMessage)
stopifnot(identical(msg,"invalid dendrogram input"))
plot(hclust(dist(USArrests[1:4,1:2])))
"#,
    )
    .unwrap();
}
