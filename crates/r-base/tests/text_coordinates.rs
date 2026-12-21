#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn text_coordinates() {
    let mut session = Session::try_new().expect("initialize session");
    session.eval_script(r#"
plot.new()
err <- tryCatch(text(list(5, 6), labels="a"), error=identity)
stopifnot(identical(conditionCall(err), quote(xy.coords(x, y, recycle=TRUE, setLab=FALSE))),
          identical(conditionMessage(err), "'x' is a list, but does not have components 'x' and 'y'"))
text.marker <- function(x, ...) "method"
stopifnot(identical(text(structure(1, class="marker")), "method"))
k <- 0L
arg <- function(x) { gc(); k <<- k + 1L; x }
out <- withVisible(text(arg(list(x=c(.2, .3), y=.2)), labels=arg(c("A", "B")), srt=35))
stopifnot(identical(k, 2L), identical(out, list(value=NULL, visible=FALSE)))
"#).unwrap();
    let labels = session
        .heap
        .graphics
        .scene()
        .operations()
        .iter()
        .filter_map(|op| match op {
            r_graphics_engine::DrawOperation::Text { text, params, .. } => {
                Some((text.as_str(), params.text_angle))
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(labels, [("A", 35.), ("B", 35.)]);
}
