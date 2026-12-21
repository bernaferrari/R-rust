//! Contracts shared by the embedding and browser graphics sessions.
use r_graphics_engine::{Color, DrawOperation, PathCommand};
use r_runtime::embed::PureSession;

#[test]
fn grid_draws_recycled_root_units_on_the_current_device() {
    let mut session = PureSession::try_new().expect("initialize session");
    let scene = session
        .record_scene(
            "library(grid)
         grid.newpage()
         grid.rect(x=unit(0.25, c('npc','inch')), y=0.75,
                   width=unit(10,'bigpts'), height=unit(0.5,'inches'),
                   just=c('left','top'), gp=gpar(fill=c('red','blue'), col=NA))
         grid.text(c('left','right'), x=c(.25,.75), y=.5)",
            200,
            120,
        )
        .unwrap();
    let [
        DrawOperation::Clear(_),
        DrawOperation::Path(left),
        DrawOperation::Path(right),
        DrawOperation::Text { text: a, .. },
        DrawOperation::Text { text: b, .. },
    ] = scene.operations()
    else {
        panic!("unexpected grid scene: {:?}", scene.operations());
    };
    assert_eq!(left.commands[0], PathCommand::MoveTo(50., 30.));
    assert_eq!(left.commands[2], PathCommand::LineTo(60., 66.));
    assert_eq!(right.commands[0], PathCommand::MoveTo(18., 30.));
    assert_eq!(left.fill, Color::RED);
    assert_eq!(right.fill, Color::BLUE);
    assert_eq!((a.as_str(), b.as_str()), ("left", "right"));
}

#[test]
fn grid_loads_lazily_and_its_names_belong_to_one_session() {
    for _ in 0..2 {
        let mut session = PureSession::try_new().expect("initialize session");
        let output = session
            .eval_output(
                "cat('grid' %in% loadedNamespaces())
             x <- grid::rectGrob()
             cat('grid' %in% loadedNamespaces(), 'package:grid' %in% search(), x$name)
             library(grid)
             cat('package:grid' %in% search(), is.grob(rectGrob()))",
            )
            .unwrap();
        assert_eq!(
            output.split_whitespace().collect::<String>(),
            "FALSETRUEFALSEGRID.rect.1TRUETRUE"
        );
    }
}

#[test]
fn correlation_keeps_matrix_axes_and_computes_each_column_pair() {
    let mut session = PureSession::try_new().expect("initialize session");
    let values = session
        .eval_output(
            "x <- cbind(a=c(1,2,3), b=c(3,1,2))
         r <- cor(x)
         cat(identical(dim(r),c(2L,2L)), identical(dimnames(r),list(c('a','b'),c('a','b'))),
             r[1,1], r[1,2], r[2,1], r[2,2])",
        )
        .unwrap();
    assert_eq!(values.trim(), "TRUE TRUE 1 -0.5 -0.5 1");
}

#[test]
fn interpreted_callers_can_edit_custom_grobs_and_preserve_quoted_arguments() {
    let mut session = PureSession::try_new().expect("initialize session");
    let result = session
        .eval_output(
            "jit <- compiler::enableJIT(0)
         library(grid)
         result <- local({
             editDetails.custom <- function(x, specs) x$field + specs$field
             g <- grob(field=1, cl='custom')
             editGrob(g, field=3)
         })
         e <- new.env()
         e$x <- 42
         quoted <- do.call(identity, list(quote(x)), quote=TRUE, envir=e)
         cat(compiler::enableJIT(-1), result, identical(quoted, quote(x)))",
        )
        .unwrap();
    assert_eq!(result.trim(), "0 6 TRUE");
    assert_eq!(
        session
            .eval_output("compiler::enableJIT(jit)")
            .unwrap()
            .trim(),
        "[1] 0"
    );
}

#[test]
fn rotated_viewport_maps_each_primitive_and_restores_the_parent() {
    let mut session = PureSession::try_new().expect("initialize session");
    let scene = session
        .record_scene(
            r#"
        library(grid)
        grid.newpage()
        pushViewport(viewport(angle=90,width=.5,height=.5,name='outer'))
        grid.rect(width=1,height=1)
        grid.circle(x=0,y=0,r=unit(5,'bigpts'))
        grid.text('rotated',rot=-15)
        grid.rect(width=1,height=1,vp=viewport(angle=-90))
        stopifnot(current.rotation()==90)
        popViewport()
        stopifnot(current.rotation()==0)
        "#,
            200,
            120,
        )
        .unwrap();
    let [
        DrawOperation::Clear(_),
        DrawOperation::Path(rect),
        DrawOperation::Path(circle),
        DrawOperation::Text { params, .. },
        DrawOperation::Path(inner),
    ] = scene.operations()
    else {
        panic!("unexpected grid scene: {:?}", scene.operations());
    };
    assert_eq!(
        rect.commands,
        [
            PathCommand::MoveTo(70., 110.),
            PathCommand::LineTo(70., 10.),
            PathCommand::LineTo(130., 10.),
            PathCommand::LineTo(130., 110.),
            PathCommand::Close,
        ]
    );
    assert_eq!(circle.commands[0], PathCommand::MoveTo(135., 110.));
    assert_eq!(params.text_angle, 75.);
    assert_eq!(inner.commands[0], PathCommand::MoveTo(50., 30.));
    assert_eq!(inner.commands[2], PathCommand::LineTo(150., 90.));
}

#[test]
fn rotated_grid_coordinates_survive_navigation_and_replay() {
    let mut session = PureSession::try_new().expect("initialize session");
    session
        .record_scene(
            r#"
        library(grid)
        grid.newpage()
        pushViewport(viewport(name='outer', width=.5, height=.5, angle=90))
        pushViewport(viewport(name='inner', x=.5,y=.25,width=.5,height=.25,
                              angle=-30,just=c('right','bottom')))
        grid.rect()
        saved <- recordPlot()
        grid.newpage()
        replayPlot(saved)
        stopifnot(current.rotation()==60)
        xy <- deviceLoc(unit(c(0,1),'npc'),unit(0,'npc'),TRUE)
        stopifnot(max(abs(xy$x-c(2.75,3.5)))<1e-10,
                  max(abs(xy$y-c(2-sqrt(3)*.75,2)))<1e-10)
        upViewport()
        stopifnot(current.rotation()==90)
        downViewport('inner')
        stopifnot(current.rotation()==60)
        "#,
            432,
            288,
        )
        .unwrap();
}

#[test]
fn viewport_clip_follows_rotated_ancestors_and_navigation() {
    let mut session = PureSession::try_new().expect("initialize session");
    let scene = session
        .record_scene(
            r#"
        library(grid)
        grid.newpage()
        pushViewport(viewport(name='outer', angle=90, width=.5, height=.5, clip='on'))
        pushViewport(viewport(name='inherited', angle=45))
        grid.rect(width=3)
        pushViewport(viewport(name='outside', clip='off'))
        upViewport()
        downViewport('outside')
        seekViewport('outer')
        popViewport()
        "#,
            200,
            120,
        )
        .unwrap();
    let bounded = DrawOperation::Clip(Some([70., 10., 130., 110.]));
    let free = DrawOperation::Clip(None);
    let [
        DrawOperation::Clear(_),
        first,
        DrawOperation::Path(_),
        off,
        up,
        down,
        seek,
        pop,
    ] = scene.operations()
    else {
        panic!("unexpected grid scene: {:?}", scene.operations());
    };
    assert_eq!(
        [first, off, up, down, seek, pop],
        [&bounded, &free, &bounded, &free, &bounded, &free]
    );
}
