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
