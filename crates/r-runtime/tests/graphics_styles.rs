use r_graphics_engine::{Color, DrawOperation, Path};
use r_runtime::embed::PureSession;

fn paths(script: &str) -> Result<Vec<Path>, String> {
    let mut session = PureSession::try_new().map_err(|err| err.to_string())?;
    let code = format!("par(mar=rep(0,4));plot.new();plot.window(c(0,8),c(0,8));{script}");
    let scene = session.record_scene(&code, 480, 360)?;
    Ok(scene
        .operations()
        .iter()
        .filter_map(|op| match op {
            DrawOperation::Path(p) => Some(p.clone()),
            _ => None,
        })
        .collect())
}

#[test]
fn independent_style_periods_match_gnu_segments_and_rectangles() {
    for script in [
        "segments(0:5,0,0:5,6,col='red',lwd=c(1,2,3),lty=c(1,2))",
        "rect(0:5,0,1:6,1,border='red',col=NA,lwd=c('1','2','3'),lty=c('solid','dashed'))",
        "abline(h=1:3,v=1:3,col='red',lwd=c(1,2,3),lty=c(1,2))",
        "arrows(0:5,0,0:5,6,code=0,col='red',lwd=c(1,2,3),lty=c(1,2))",
    ] {
        let paths = paths(script).expect("run graphics probe");
        assert_eq!(paths.len(), 6, "{script}");
        for (i, p) in paths.iter().enumerate() {
            let width = [1., 2., 3.][i % 3];
            assert_eq!(p.stroke.color, Color::RED, "{script}");
            assert_eq!(p.stroke.width, width, "{script}");
            let dash = p.stroke.dash_pattern.as_ref().map(|d| d.intervals.clone());
            assert_eq!(
                dash,
                (i % 2 == 1).then(|| vec![4. * width, 4. * width]),
                "{script}"
            );
        }
    }
}

#[test]
fn skipped_segments_keep_their_style_index() {
    let marks = paths(
        "segments(c(1,NA,3,4,5,6),1,y1=6,col=c('red','blue'),lwd=c(NA,2,3,-1,0,4),lty=c(7,2))",
    )
    .expect("run graphics probe");
    assert_eq!(marks.len(), 3);
    assert_eq!(marks[0].stroke.color, Color::RED);
    assert_eq!(marks[0].stroke.width, 3.);
    assert!(marks[0].stroke.dash_pattern.is_none());
    assert!(marks[1].stroke.width > 0.);
    assert_eq!(marks[2].stroke.width, 4.);
    assert_eq!(marks[2].stroke.color, Color::BLUE);
    let marks = paths("segments(1:3,1,y1=6,lty=c(0,1,1),col=c('red',NA,'blue'))")
        .expect("run graphics probe");
    assert_eq!(marks.len(), 1);
    assert_eq!(marks[0].stroke.color, Color::BLUE);
    let marks = paths("segments(1,1,2,2,lty='a2',lwd=2)").expect("run graphics probe");
    assert_eq!(
        marks[0].stroke.dash_pattern.as_ref().unwrap().intervals,
        vec![20., 4.]
    );
}

#[test]
fn polygon_recycles_by_completed_run_with_one_inline_width() {
    // GNU plot.c C_polygon passes only fill, border and lty per run.
    // The uncompressed PDF oracle uses 0.75pt for all three borders.
    let marks = paths(
        "polygon(c(0,1,0,NA,NA,2,3,2,NA,4,5,4),c(0,0,1,NA,NA,0,0,1,NA,0,0,1),border=c('red','blue'),col=c('blue','red'),lwd=c(1,2),lty=c(1,2))",
    ).expect("run graphics probe");
    assert_eq!(marks.len(), 3);
    for (i, p) in marks.iter().enumerate() {
        assert_eq!(p.stroke.width, 1.);
        assert_eq!(p.stroke.color, [Color::RED, Color::BLUE][i % 2]);
        assert_eq!(p.fill, [Color::BLUE, Color::RED][i % 2]);
        assert_eq!(p.stroke.dash_pattern.is_some(), i == 1);
    }
}

#[test]
fn legend_draws_independent_line_keys() {
    let marks = paths(
        "legend('topright',c('Raw','Smooth','Twice'),pch=c(1,-1,-1),lwd=c(1,4,2),lty=c(0,2,3),col=c('black','red','blue'))",
    ).expect("run graphics probe");
    for (color, width, dashes) in [(Color::RED, 4., [16., 16.]), (Color::BLUE, 2., [2., 6.])] {
        assert!(marks.iter().any(|p| {
            p.stroke.color == color
                && p.stroke.width == width
                && p.stroke
                    .dash_pattern
                    .as_ref()
                    .is_some_and(|d| d.intervals == dashes)
        }));
    }
}

#[test]
fn line_style_admission_warnings_and_recovery_match_gnu() {
    let mut session = PureSession::try_new().expect("initialize session");
    let script = r#"par(mar=rep(0,4)); plot(1:5)
probe <- function(tag,expr) cat(tag,"|",tryCatch(withCallingHandlers({force(expr);"ok"},warning=function(w){cat("W:",conditionMessage(w),"|",sep="");invokeRestart("muffleWarning")}),error=conditionMessage),"\n",sep="")
probe("legend",legend('topright',c('Raw','Smooth','Twice'),pch=c(1,-1,-1),lwd=c(1,4,2),lty=c(0,2,3),col=1:3))
probe("matplot",matplot(1:4,cbind(1:4,4:1),type="l",lwd=c(1,4),lty=c(1,2),col=c("red","blue")))
for (w in list(c(1,2,3),c("1","2"),NA,-1,0,NaN,Inf,numeric(),"bad")) { par(lwd=1); probe("lwd",segments(1:3,1,1:3,3,lwd=w)) }
for (t in list(NA,NA_integer_,NA_character_,7,-1,TRUE,1.5,"1","FF","123","10","bad","zz",integer(),c(1,-1))) probe("lty",segments(1:3,1,1:3,3,lty=t))
probe("rect",rect(1:3,1,2:4,3,border="red",lwd=c(1,2,3),lty=c(1,2)))
probe("polygon",polygon(c(1,2,1,NA,2,3,2),c(1,1,2,NA,1,1,2),lty=c(1,2),lwd=c(1,2)))
probe("after",segments(1,1,3,3,lwd=1,lty=2))
probe("missing",segments(1,2))
probe("default",segments(1:3,1,y1=4,lty=2))
probe("late-bad",rect(1,1,2,2,lty=c(1,-2)))
probe("polygon-width",polygon(c(1,2,1),c(1,1,2),lwd=0))
probe("recover",segments(1,1,2,2,lty="13",lwd=2))
"#;
    assert_eq!(
        session.eval_output(script).unwrap(),
        r#"legend|ok
matplot|ok
lwd|ok
lwd|ok
lwd|ok
lwd|ok
lwd|ok
lwd|ok
lwd|'lwd' must be non-negative and finite
lwd|ok
W:NAs introduced by coercion|lwd|ok
lty|invalid line type
lty|invalid line type
lty|invalid hex digit in 'color' or 'lty'
lty|ok
lty|invalid line type
lty|invalid line type
lty|ok
lty|invalid line type: must be length 2, 4, 6 or 8
lty|ok
lty|invalid line type: must be length 2, 4, 6 or 8
lty|invalid line type: zeroes are not allowed
lty|invalid line type: must be length 2, 4, 6 or 8
lty|invalid hex digit in 'color' or 'lty'
lty|ok
lty|invalid line type
rect|ok
polygon|ok
after|ok
missing|one of 'x1' and 'y1' must be given
default|ok
late-bad|invalid line type
polygon-width|invalid value specified for graphical parameter "lwd"
recover|ok
"#
    );
}

#[test]
fn abline_dispatches_regression_models_and_respects_intercept_terms() {
    for (setup, model, reference) in [
        ("fit <- lm(mpg ~ wt, data=mtcars)", "fit", "coef(fit)"),
        ("fit <- lm(mpg ~ wt, data=mtcars)", "reg=fit", "coef(fit)"),
        (
            "fit <- lm(mpg ~ wt, data=mtcars)",
            "coef=coef(fit)",
            "coef(fit)",
        ),
        (
            "fit <- lm(mpg ~ wt - 1, data=mtcars)",
            "fit",
            "0,coef(fit)[1]",
        ),
        ("fit <- lm(mpg ~ 1, data=mtcars)", "fit", "coef(fit)[1],0"),
        (
            "coef.demo <- function(object, ...) c(1,2); fit <- structure(list(),class='demo')",
            "fit",
            "1,2",
        ),
    ] {
        let actual = paths(&format!("{setup}; abline({model},col='red',lwd=3)"))
            .expect("run graphics probe");
        let expected = paths(&format!("{setup}; abline({reference})")).expect("run graphics probe");
        assert_eq!(actual.len(), 1, "{setup}");
        assert_eq!(actual[0].commands, expected[0].commands, "{setup}: {model}");
        assert_eq!(actual[0].stroke.color, Color::RED);
        assert_eq!(actual[0].stroke.width, 3.);
    }
}

#[test]
fn embedded_pages_use_the_background_at_plot_start() {
    let mut session = PureSession::try_new().expect("initialize session");
    for (code, expected) in [
        ("plot.new()", Color::WHITE),
        ("par(bg='#000000');plot.new();par(bg='red')", Color::BLACK),
        ("plot.new()", Color::RED),
        ("par(bg='transparent');plot.new()", Color::WHITE),
    ] {
        let scene = session.record_scene(code, 480, 360).unwrap();
        assert_eq!(
            scene.operations()[0],
            DrawOperation::Clear(expected),
            "{code}"
        );
    }
}

#[test]
fn boxplots_recycle_fill_and_border_by_group_including_outliers() {
    let marks = paths(
        "par(fg='white',bg='black');boxplot(list(1:5,1:5,c(1:12,99,100)), col=c('red','blue'), border=c('blue','white'))",
    ).expect("run graphics probe");
    assert_eq!(marks.len(), 20);
    for (group, expected_fill, expected_stroke) in [
        (0, Color::RED, Color::BLUE),
        (1, Color::BLUE, Color::WHITE),
        (2, Color::RED, Color::BLUE),
    ] {
        let start = group * 6;
        assert_eq!(marks[start].fill, expected_fill);
        for mark in &marks[start..start + 6] {
            assert_eq!(mark.stroke.color, expected_stroke);
        }
    }
    for outlier in &marks[18..] {
        assert_eq!(outlier.stroke.color, Color::BLUE);
    }
}

#[test]
fn boxplot_defaults_and_component_overrides_follow_the_device() {
    let marks =
        paths("par(bg='black', fg='white');boxplot(c(1:5,100))").expect("run graphics probe");
    assert_eq!(marks.len(), 7);
    assert_eq!(
        marks[0].fill,
        Color {
            r: 211,
            g: 211,
            b: 211,
            a: 255
        }
    );
    assert!(marks.iter().all(|mark| mark.stroke.color == Color::WHITE));

    let marks = paths(
        "boxplot(c(1:5,100), border='red', col=NA, medcol='blue', whiskcol='white', staplecol='blue', outcol='white')",
    ).expect("run graphics probe");
    assert_eq!(marks[0].fill.a, 0);
    assert_eq!(
        marks.iter().map(|p| p.stroke.color).collect::<Vec<_>>(),
        [
            Color::RED,
            Color::BLUE,
            Color::WHITE,
            Color::WHITE,
            Color::BLUE,
            Color::BLUE,
            Color::WHITE
        ]
    );
}
