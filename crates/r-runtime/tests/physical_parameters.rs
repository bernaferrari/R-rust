use r_runtime::embed::PureSession;

// Public output captured with the pinned GNU R, using explicit physical devices.

#[test]
fn pdf_drawable_region_and_device_switches_follow_the_selected_paper() {
    let code = r#"
report <- function(tag) {
 z <- c(par("ps"),par("cra"),par("din"),par("fin"),par("pin"),
        grconvertX(0:1,"ndc","device"),grconvertY(0:1,"ndc","device"))
 cat(tag,"|",paste(sprintf("%.8g",z),collapse=","),"\n",sep="")
}
pdf(NULL,width=6,height=4,pointsize=9.9,paper="letter")
report("letter")
pdf(NULL,width=0,height=9,pointsize=2,paper="a4r",pagecentre=FALSE)
report("a4r")
invisible(dev.off())
report("restore")
invisible(dev.off())
options(papersize="legal")
pdf(NULL,width=18,height=15,paper="default")
report("legal")
invisible(dev.off())
tryCatch(pdf(NULL,paper="not-a-page"),error=function(e)cat(conditionMessage(e),"\n",sep=""))
"#;
    assert_eq!(
        PureSession::try_new()
            .expect("initialize session")
            .eval_output(code)
            .unwrap(),
        concat!(
            "letter|9,8.1,10.8,6,4,6,4,5.07,2.62,90,522,252,540\n",
            "a4r|6,5.4,7.2,11.192913,7.7677165,11.192913,7.7677165,10.572913,6.8477165,0,805.88976,0,559.27559\n",
            "restore|9,8.1,10.8,6,4,6,4,5.07,2.62,90,522,252,540\n",
            "legal|12,10.8,14.4,8,13.5,8,13.5,6.76,11.66,18,594,18,990\n",
            "invalid paper type 'not-a-page' (pdf)\n",
        )
    );
}

#[test]
fn inch_margins_survive_resets_and_panel_selection() {
    let code = r#"
report <- function(tag) {
 z <- c(par("cex"),par("csi"),par("mex"),par("mfg"),par("mai"),par("mar"),par("omi"),par("oma"),par("fig"),par("pin"))
 cat(tag,"|",paste(sprintf("%.6g",z),collapse=","),"\n",sep="")
}
pdf(NULL,width=8,height=6,pointsize=15)
par(mai=c(.25,.5,.75,.25),omi=rep(.25,4))
plot.new()
par(cex=1.2)
report("pending")
par(mex=.5)
report("applied")
par(mfrow=c(2,2))
plot.new()
plot.new()
report("row")
par(mfcol=c(2,3))
plot.new()
plot.new()
report("column")
par(mfg=c(2,3))
report("selected")
invisible(dev.off())
"#;
    assert_eq!(
        PureSession::try_new()
            .expect("initialize session")
            .eval_output(code)
            .unwrap(),
        concat!(
            "pending|1.2,0.25,1,1,1,1,1,0.25,0.5,0.75,0.25,1,2,3,1,0.25,0.25,0.25,0.25,1,1,1,1,0,1,0,1,6.75,4.5\n",
            "applied|1.2,0.3,0.5,1,1,1,1,0.25,0.5,0.75,0.25,1.66667,3.33333,5,1.66667,0.25,0.25,0.25,0.25,1.66667,1.66667,1.66667,1.66667,0,1,0,1,6.75,4.5\n",
            "row|0.83,0.2075,1,1,2,2,2,0.25,0.5,0.75,0.25,1.20482,2.40964,3.61446,1.20482,0.25,0.25,0.25,0.25,1.20482,1.20482,1.20482,1.20482,0.5,1,0.5,1,3,1.75\n",
            "column|0.66,0.165,1,2,1,2,3,0.25,0.5,0.75,0.25,1.51515,3.0303,4.54545,1.51515,0.25,0.25,0.25,0.25,1.51515,1.51515,1.51515,1.51515,0,0.333333,0,0.5,1.75,1.75\n",
            "selected|0.66,0.165,1,2,3,2,3,0.25,0.5,0.75,0.25,1.51515,3.0303,4.54545,1.51515,0.25,0.25,0.25,0.25,1.51515,1.51515,1.51515,1.51515,0.666667,1,0,0.5,1.75,1.75\n",
        )
    );
}

#[test]
fn new_plot_validates_normalized_regions_in_gnu_order() {
    let code = r#"
probe <- function(tag, before) {
 pdf(NULL,width=8,height=6)
 force(before)
 tryCatch({plot.new();cat(tag,"|ok\n",sep="")},error=function(e)cat(tag,"|",conditionMessage(e),"\n",sep=""))
 invisible(dev.off())
}
probe("outer",par(omi=rep(4,4)))
probe("inner",par(mai=rep(4,4)))
probe("fin",par(fin=c(10,9)))
probe("pin",par(pin=c(10,9)))
probe("omd",par(omd=c(.8,.2,.8,.2)))
probe("plt",par(plt=c(.1,1.1,.1,.9)))
probe("zero",par(plt=c(.1,.1,.1,.1)))
probe("negfin",par(fin=c(-2,-2)))
probe("fsmall",par(fin=c(.5,.5)))
probe("tiny",par(mfrow=c(6,6)))

pdf(NULL,width=8,height=6)
probe <- function(tag) {
 tryCatch({plot.new();cat(tag,"|ok\n",sep="")},error=function(e)cat(tag,"|",conditionMessage(e),"\n",sep=""))
}
par(mar=rep(0,4))
par(plt=c(.1,1+1e-8,.1,.9))
probe("epsilon")
par(plt=c(.1,1+1e-6,.1,.9))
probe("outside")
par(plt=c(0,1,0,1))
probe("restored")
invisible(dev.off())
"#;
    assert_eq!(
        PureSession::try_new()
            .expect("initialize session")
            .eval_output(code)
            .unwrap(),
        concat!(
            "outer|figure margins too large\n",
            "inner|figure margins too large\n",
            "fin|figure region too large\n",
            "pin|plot region too large\n",
            "omd|ok\n",
            "plt|plot region too large\n",
            "zero|figure margins too large\n",
            "negfin|outer margins too large (figure region too small)\n",
            "fsmall|figure margins too large\n",
            "tiny|figure margins too large\n",
            "epsilon|ok\n",
            "outside|plot region too large\n",
            "restored|ok\n",
        )
    );
}

#[test]
fn postscript_floors_pointsize_and_limits_it_to_the_physical_sheet() {
    let code = r#"
for (ps in c(0,1,5,9.8,12,99,900)) {
 f <- tempfile(fileext=".ps")
 postscript(f,width=8.25,height=5.5,paper="special",horizontal=FALSE,pointsize=ps)
 cat(ps,par("ps"),par("cra"),par("csi"),par("din"),"\n")
 invisible(dev.off())
 unlink(f)
}
"#;
    assert_eq!(
        PureSession::try_new()
            .expect("initialize session")
            .eval_output(code)
            .unwrap(),
        concat!(
            "0 6 5.4 7.2 0.1 8.25 5.5 \n",
            "1 6 5.4 7.2 0.1 8.25 5.5 \n",
            "5 6 5.4 7.2 0.1 8.25 5.5 \n",
            "9.8 9 8.1 10.8 0.15 8.25 5.5 \n",
            "12 12 10.8 14.4 0.2 8.25 5.5 \n",
            "99 99 89.1 118.8 1.65 8.25 5.5 \n",
            "900 594 534.6 712.8 9.9 8.25 5.5 \n",
        )
    );
}

#[test]
fn centred_pdf_retains_the_sheet_and_offsets_the_plot_clip() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.enable_browser_files();
    session
        .eval_output(
            r#"
pdf("page.pdf",width=6,height=4,paper="letter",compress=FALSE)
par(mar=rep(0,4))
plot.new()
invisible(dev.off())
"#,
        )
        .unwrap();
    let bytes = session.export_file("page.pdf").unwrap();
    let pdf = String::from_utf8_lossy(&bytes);
    assert!(pdf.contains("/MediaBox [0 0 612 792]"));
    assert!(pdf.contains("90 252 432 288 re W n"));
}
