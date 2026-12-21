use r_base::session::Session;
use r_graphics_engine::{Color, DrawOperation};

#[test]
fn png_physical_units_and_constructor_errors() {
    Session::try_new().expect("initialize session").eval_script(r##"
check <- function(width,height,units,res,expected,bg) {
    png(filename=tempfile(fileext=".png"),width=width,height=height,units=units,res=res,bg=bg,pointsize=14)
    stopifnot(isTRUE(all.equal(dev.size("in"),expected)),isTRUE(all.equal(par("din"),expected)),identical(par("bg"),bg),par("ps")==14)
    invisible(dev.off())
}
check(600,900,"px",150,c(4,6),"red")
check(6,4,"in",144,c(6,4),"#123456")
check(2.54,5.08,"cm",100,c(1,2),"transparent")
check(25.4,50.8,"mm",100,c(1,2),"white")
err <- function(x)tryCatch({force(x);invisible(dev.off());""},error=conditionMessage)
stopifnot(identical(err(png("",width=2)),"'filename' must be a non-empty character string"),
          identical(err(png(width=NA)),"invalid width"),
          identical(err(png(height=numeric())),"invalid height"),
          identical(err(png(units="in")),"'res' must be specified unless 'units = \"px\"'"),
          identical(err(png(bg="bogus")),"invalid color name 'bogus'"))
"##).unwrap();
}

#[test]
fn png_background_changes_only_on_page_boundaries() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r#"
        png(tempfile(),bg="red",width=4,height=3,units="in",res=144)
        plot.new()
        par(bg="blue")
        plot.new()
    "#,
        )
        .unwrap();
    let graphics = &session.heap.graphics;
    assert_eq!(graphics.scene().dimensions(), (288, 216));
    assert_eq!(
        graphics.file_pages()[0].operations()[0],
        DrawOperation::Clear(Color::RED)
    );
    assert_eq!(
        graphics.scene().operations()[0],
        DrawOperation::Clear(Color::BLUE)
    );
}
