#![forbid(unsafe_code)]
use r_base::session::Session;
#[test]
fn symmetric_heatmap_reverses_row_dendrogram_and_evaluates_overlay() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
m <- matrix(c(4, 1, 6, 2, 7, 9, 1, 2, 3), 3L)
counter <- 0L
h <- heatmap(m, symm=TRUE, keep.dendro=TRUE, add.expr={counter <- counter + 1L})
stopifnot(identical(names(h), c("rowInd","colInd","Rowv","Colv")),
          identical(h$rowInd, h$colInd),
          inherits(h$Rowv, "dendrogram"), inherits(h$Colv, "dendrogram"),
          identical(order.dendrogram(h$Rowv), rev(h$rowInd)),
          identical(order.dendrogram(h$Colv), h$colInd),
          identical(counter, 1L))
h <- heatmap(m, symm=TRUE, Rowv=NA, keep.dendro=TRUE)
stopifnot(identical(h$rowInd, 1:3), identical(h$colInd, 1:3),
          is.null(h$Rowv), is.null(h$Colv))
stopifnot(identical(tryCatch(heatmap(matrix(1:3)), error=conditionMessage),
                    "'x' must have at least 2 rows and 2 columns"))
"#,
        )
        .unwrap();
}
