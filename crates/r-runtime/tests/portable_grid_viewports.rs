//! The headless device defines an inch as 72 points, matching PDF.
#![cfg(feature = "renderplot-device")]

use r_runtime::embed::PureSession;

#[test]
fn up_preserves_named_child_and_down_restores_it() {
    let mut session = PureSession::new();
    assert!(
        session
            .render_with_dimensions(
                "
            library(grid)
            grid.newpage()
            pushViewport(viewport(name='outer'))
            pushViewport(viewport(name='left'))
            upViewport()
            pushViewport(viewport(name='right'))
            upViewport()
            downViewport('left')
            upViewport()
            downViewport('right')
            upViewport()
        ",
                200,
                100
            )
            .is_ok()
    );
}

#[test]
fn pop_removes_child_while_up_keeps_it() {
    let mut session = PureSession::new();
    assert!(
        session
            .render_with_dimensions(
                "
            library(grid)
            grid.newpage()
            pushViewport(viewport(name='outer'))
            pushViewport(viewport(name='gone'))
            popViewport()
            pushViewport(viewport(name='kept'))
            upViewport()
            downViewport('kept')
            upViewport()
        ",
                200,
                100
            )
            .is_ok()
    );
    assert!(
        session
            .render_with_dimensions(
                "
            library(grid)
            grid.newpage()
            pushViewport(viewport(name='outer'))
            pushViewport(viewport(name='gone'))
            popViewport()
            downViewport('gone')
        ",
                200,
                100
            )
            .is_err()
    );
}

#[test]
fn seek_preserves_nested_branch_for_down_navigation() {
    let mut session = PureSession::new();
    assert!(
        session
            .render_with_dimensions(
                "
            library(grid)
            grid.newpage()
            pushViewport(viewport(name='outer'))
            pushViewport(viewport(name='inner'))
            pushViewport(viewport(name='leaf'))
            seekViewport('outer')
            downViewport('inner')
            downViewport('leaf')
            upViewport(2)
            seekViewport('outer')
            upViewport()
        ",
                200,
                100
            )
            .is_ok()
    );
}

#[test]
fn seek_finds_sibling_and_repeated_names_in_persisted_tree() {
    let mut session = PureSession::new();
    assert!(
        session
            .render_with_dimensions(
                "
            library(grid)
            grid.newpage()
            pushViewport(viewport(name='outer'))
            pushViewport(viewport(name='left'))
            pushViewport(viewport(name='same'))
            upViewport(2)
            pushViewport(viewport(name='right'))
            pushViewport(viewport(name='same'))
            seekViewport('left')
            seekViewport('same')
            upViewport()
            seekViewport('right')
            downViewport('same')
            upViewport()
        ",
                200,
                100
            )
            .is_ok()
    );
}

#[test]
fn repeated_child_names_restore_the_correct_parent_coordinates() {
    let mut session = PureSession::new();
    session
        .render_with_dimensions(
            "
            library(grid)
            grid.newpage()
            pushViewport(viewport(name='outer'))
            pushViewport(viewport(name='left',width=.2))
            left<-convertWidth(unit(1,'npc'),'inches',TRUE)
            upViewport()
            pushViewport(viewport(name='right',width=.7))
            right<-convertWidth(unit(1,'npc'),'inches',TRUE)
            upViewport()
            seekViewport('left')
            left_again<-convertWidth(unit(1,'npc'),'inches',TRUE)
            upViewport()
            seekViewport('right')
            right_again<-convertWidth(unit(1,'npc'),'inches',TRUE)
            upViewport()
        ",
            200,
            100,
        )
        .unwrap();
    session
        .eval_output(
            "stopifnot(abs(left - 0.2 * 200 / 72) < 1e-6,
                       abs(right - 0.7 * 200 / 72) < 1e-6,
                       abs(left - left_again) < 1e-12,
                       abs(right - right_again) < 1e-12)",
        )
        .unwrap();
}

#[test]
fn vp_path_selects_repeated_nested_names() {
    let mut session = PureSession::new();
    assert!(
        session
            .render_with_dimensions(
                "
            library(grid)
            grid.newpage()
            pushViewport(viewport(name='outer'))
            pushViewport(viewport(name='left'))
            pushViewport(viewport(name='same',width=.2))
            upViewport(2)
            pushViewport(viewport(name='right'))
            pushViewport(viewport(name='same',width=.7))
            seekViewport(vpPath('outer','left','same'))
            a<-convertWidth(unit(1,'npc'),'inches',TRUE)
            seekViewport(vpPath('outer','right','same'))
            b<-convertWidth(unit(1,'npc'),'inches',TRUE)
            upViewport(3)
        ",
                200,
                100
            )
            .is_ok()
    );
    session
        .eval_output("stopifnot(all(abs(c(a,b)-c(.2,.7)*200/72)<1e-12))")
        .unwrap();
}

#[test]
fn replay_restores_grid_tree_for_down_and_conversion() {
    let mut session = PureSession::new();
    session
        .render_with_dimensions(
            "
            library(grid)
            grid.newpage()
            pushViewport(viewport(name='outer'))
            pushViewport(viewport(name='inner',width=.4))
            p<-recordPlot()
            grid.newpage()
            replayPlot(p)
            upViewport()
            downViewport('inner')
            restored<-convertWidth(unit(1,'npc'),'inches',TRUE)
            upViewport()
        ",
            200,
            100,
        )
        .unwrap();
    session
        .eval_output("stopifnot(abs(restored-.4*200/72)<1e-12)")
        .unwrap();
}

#[test]
fn resized_replay_restores_coordinates_and_invalid_metadata_keeps_current_grid() {
    let mut session = PureSession::new();
    session
        .render_with_dimensions(
            "
            library(grid)
            grid.newpage()
            pushViewport(viewport(name='outer',width=.4))
            p<-recordPlot()
            popViewport()
            p2<-recordPlot()
        ",
            200,
            100,
        )
        .unwrap();
    session
        .render_with_dimensions(
            "
            replayPlot(p)
            resized<-convertWidth(unit(1,'npc'),'inches',TRUE)
            bad<-p
            attr(bad,'rport.grid.commands')<-list(page=NULL,down=list())
            stopifnot(inherits(try(replayPlot(bad),silent=TRUE),'try-error'))
            after_bad<-convertWidth(unit(1,'npc'),'inches',TRUE)
            replayPlot(p2)
            after_pop<-convertWidth(unit(1,'npc'),'inches',TRUE)
        ",
            400,
            200,
        )
        .unwrap();
    assert_eq!(
        session
            .eval_output("all(abs(c(resized,after_bad,after_pop)-c(.4,.4,1)*400/72)<1e-12)")
            .unwrap(),
        "[1] TRUE\n"
    );
}

#[test]
fn string_and_grob_widths_match_gnu_r_4_6_1() {
    // 72 points per inch on the portable device. Compare ratios so each
    // renderer can use its own font metrics.
    let mut session = PureSession::new();
    session.render_with_dimensions(r#"
        library(grid)
        grid.newpage()
        near <- function(a, b) isTRUE(all.equal(as.numeric(a), as.numeric(b), tolerance=1e-4))
        w <- function(x) as.numeric(convertWidth(x, 'inches', TRUE))
        h <- function(x) as.numeric(convertHeight(x, 'inches', TRUE))
        sw <- w(stringWidth('abc'))
        sh <- h(stringHeight('abc'))
        wa <- w(stringWidth('a'))
        pushViewport(viewport(gp=gpar(fontsize=20)))
        sw20 <- w(stringWidth('abc'))
        sh20 <- h(stringHeight('abc'))
        popViewport()
        pushViewport(viewport(gp=gpar(cex=2)))
        swcex <- w(stringWidth('abc'))
        popViewport()
        pushViewport(viewport(gp=gpar(fontsize=20)))
        override <- w(grobWidth(textGrob('abc', gp=gpar(fontsize=12))))
        popViewport()
        cells <- numeric(8)
        pushViewport(viewport(width=unit(6,'inches'), height=unit(2,'inches'),
            layout=grid.layout(2, 2, widths=unit(c(1,2),'null'), heights=unit(c(1,3),'null'),
                respect=matrix(c(1,0,0,0), 2, 2))))
        k <- 1
        for (r in 1:2) for (col in 1:2) {
            pushViewport(viewport(layout.pos.row=r, layout.pos.col=col))
            cells[k] <- w(unit(1,'npc'))
            cells[k+1] <- h(unit(1,'npc'))
            k <- k+2
            popViewport()
        }
        popViewport()
        flags <- c(
            near(w(stringWidth('')), 0),
            near(h(stringHeight('')), sh),
            near(h(stringHeight('a')), sh),
            near(h(stringHeight(c('a','bb'))), c(sh, sh)),
            length(stringWidth(c('a','bb','ccc'))) == 3L,
            near(w(stringWidth(c('a','bb')))[1], wa),
            near(sw20 / sw, 20/12),
            near(sh20 / sh, 20/12),
            near(swcex / sw, 2),
            near(w(grobWidth(textGrob('abc'))), sw),
            near(h(grobHeight(textGrob('abc'))), sh),
            near(w(grobWidth(textGrob('abc', gp=gpar(fontsize=20)))), sw20),
            near(h(grobHeight(textGrob('abc', gp=gpar(fontsize=20)))), sh20),
            near(override, sw),
            near(w(grobWidth(textGrob(c('a','abcdef')))), wa),
            w(grobWidth(textGrob(c('a','abcdef')))) < w(stringWidth('abcdef')),
            near(w(grobWidth(textGrob(c('a','a'), x=unit(c(.25,.75),'npc')))), 1 + wa),
            near(w(grobWidth(textGrob('abc', rot=90))), sh),
            near(h(grobHeight(textGrob('abc', rot=90))), sw),
            near(w(grobWidth(textGrob('abc', rot=45))), (sw + sh) / sqrt(2)),
            near(h(grobHeight(textGrob('abc', rot=45))), (sw + sh) / sqrt(2)),
            near(w(grobWidth(textGrob(''))), 0),
            near(h(grobHeight(textGrob(''))), sh),
            near(w(stringWidth(12)), w(stringWidth('12'))),
            near(w(stringWidth(NA)), w(stringWidth('NA'))),
            near(w(stringWidth(factor('abc'))), sw),
            near(w(stringWidth(expression(x+y))), w(grobWidth(textGrob(expression(x+y))))),
            near(h(stringHeight(expression(x+y))), h(grobHeight(textGrob(expression(x+y))))),
            length(stringWidth(expression(a, abc))) == 2L,
            w(stringWidth(expression(x+y))) > 0,
            near(w(grobWidth(rectGrob(width=unit(.25,'npc')))), .5),
            near(h(grobHeight(rectGrob(height=unit(.5,'npc')))), .5),
            near(w(grobWidth(circleGrob(r=unit(.2,'snpc')))), .4),
            near(h(grobHeight(circleGrob(r=unit(.2,'snpc')))), .4),
            near(cells, c(.5,.5, 5.5,.5, .5,1.5, 5.5,1.5))
        )
        empty <- tryCatch(stringWidth(character(0)), error=function(e) conditionMessage(e))
        nulls <- tryCatch(stringWidth(NULL), error=function(e) conditionMessage(e))
        parity <- paste(c(ifelse(flags, 'T', 'F'), empty, nulls), collapse='|')
        stopifnot(identical(as.character(parity), "T|T|T|T|T|T|T|T|T|T|T|T|T|T|T|T|T|T|T|T|T|T|T|T|T|T|T|T|T|T|T|T|T|T|T|'x' and 'units' must have length > 0|'x' and 'units' must have length > 0"))
    "#, 144, 72).unwrap();
}

#[test]
fn expression_metrics_through_lazy_comparison_fit_default_stack() {
    // 72 points per inch on the portable device. Compare ratios so each
    // renderer can use its own font metrics.
    let mut session = PureSession::new();
    session
        .render_with_dimensions(
            r#"
        library(grid)
        grid.newpage()
        near <- function(a, b) isTRUE(all.equal(as.numeric(a), as.numeric(b), tolerance=1e-4))
        w <- function(x) as.numeric(convertWidth(x, 'inches', TRUE))
        parity <- near(w(stringWidth(expression(x+y))), w(grobWidth(textGrob(expression(x+y)))))
        stopifnot(identical(as.character(parity), "TRUE"))
    "#,
            144,
            72,
        )
        .unwrap();
}

#[test]
fn text_units_follow_the_active_viewport_during_conversion_and_drawing() {
    let mut session = PureSession::new();
    session
        .render_with_dimensions(
            r#"
        library(grid)
        grid.newpage()
        width <- stringWidth("abc")
        measure <- function() convertWidth(width, "inches", TRUE)
        base <- measure()
        pushViewport(viewport(gp=gpar(cex=2)))
        stopifnot(abs(measure() / base - 2) < 1e-5)
        pushViewport(viewport(gp=gpar(fontsize=18)))
        stopifnot(abs(measure() / base - 3) < 1e-5)
        grid.rect(width=width, height=stringHeight("abc"))
        grid.circle(r=unit(.2, "snpc"))
        grid.text("abc", x=width)
        popViewport(2)
        stopifnot(abs(measure() / base - 1) < 1e-5)
    "#,
            144,
            72,
        )
        .unwrap();
}
