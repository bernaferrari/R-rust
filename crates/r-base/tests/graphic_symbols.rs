#![forbid(unsafe_code)]
use r_base::session::Session;
use r_graphics_engine::{Color, DrawOperation, PathCommand};

#[test]
fn all_symbol_families_preserve_physical_units_and_recycle_colors() {
    let mut s = Session::try_new().expect("initialize session");
    s.eval_script(r#"
plot.new()
plot.window(0:1,0:1)
s <- function(...) symbols(.5,.5,add=TRUE,...)
msg <- function(expr) tryCatch({force(expr);"success"},error=conditionMessage)
stopifnot(identical(msg(s(circles=numeric())), "invalid symbol parameter vector"),
          identical(msg(s(circles=-1)), "invalid symbol parameter"),
          identical(msg(s(squares=c(1,2))), "x/y/parameter length mismatch"),
          identical(msg(s(rectangles=1)), "invalid rectangles data (need 2 columns)"),
          identical(msg(s(stars=1)), "invalid stars data"),
          identical(msg(s(thermometers=1)), "invalid thermometers data (need 3 or 4 columns)"),
          identical(msg(s(boxplots=1)), "invalid 'boxplots' data (need 5 columns)"))
symbols(c(.25,.75),c(.5,.5),circles=c(.1,.2),add=TRUE,bg={gc();c("red","blue")},inches=.5)
s(squares=.3,inches=FALSE)
s(rectangles=matrix(1:2,1))
s(stars=matrix(1:4,1))
s(thermometers=matrix(c(1,2,.5),1))
s(boxplots=matrix(c(1,2,.5,.25,.75),1))
warn <- NULL
invisible(withCallingHandlers(s(thermometers=matrix(c(1,2,1.25),1)),warning=function(w){gc();warn<<-conditionMessage(w);invokeRestart("muffleWarning")}))
stopifnot(identical(warn,"'thermometers[, 3]' not in [0,1] -- may look funny"))
"#).unwrap();
    let paths = s
        .heap
        .graphics
        .scene()
        .operations()
        .iter()
        .filter_map(|op| match op {
            DrawOperation::Path(p) => Some(p),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(paths.len(), 13);
    for (i, x, r, fill) in [(0, 0.25, 18., Color::RED), (1, 0.75, 36., Color::BLUE)] {
        let (cx, cy) = s.heap.graphics.user_to_device(x, 0.5);
        assert_eq!(paths[i].commands[0], PathCommand::MoveTo(cx + r, cy));
        assert_eq!(paths[i].fill, fill);
    }
    assert_eq!(paths[4].commands.len(), 5);
    assert_eq!(paths[7].commands.len(), 4);
    assert_eq!(paths[9].commands.len(), 6);
}
