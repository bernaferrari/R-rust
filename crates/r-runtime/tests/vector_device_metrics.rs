use r_runtime::embed::PureSession;

// Public output from the pinned GNU R. Exercise the registered constructors
// separately from the public wrappers so their argument order stays pinned.

#[test]
fn registered_devices_share_the_public_constructors() {
    let code = r#"
invisible(postscriptFonts()); invisible(pdfFonts())
probe <- function(x) tryCatch({force(x);cat("ok\n")},error=function(e)cat("error|",conditionMessage(e),"\n",sep=""))
f <- tempfile(fileext=".ps")
probe(.External(grDevices:::C_PostScript, f, "special","Courier","ISOLatin1.enc","transparent","black",6,4,FALSE,13,TRUE,TRUE,FALSE,"","sample","Helvetica","srgb",TRUE,FALSE))
cat(names(dev.cur()),"\n")
if (dev.cur() > 1) {
 cat(par("din"),par("ps"),"\n"); plot.new(); text(.5,.5,"A",family="Helvetica")
 invisible(dev.off());cat(file.exists(f),"\n");unlink(f)
}
probe(.External(grDevices:::C_PostScript, f))
probe(.External(grDevices:::C_PDF, NULL,"special","Times","ISOLatin1.enc","transparent","black",6,5,11,TRUE,TRUE,"sample",NULL,1L,4L,"srgb",FALSE,FALSE,FALSE,TRUE,TRUE,TRUE,""))
cat(names(dev.cur()),"\n")
if (dev.cur() > 1) {
 cat(par("din"),par("ps"),"\n"); plot.new();text(.5,.5,"A")
 invisible(dev.off())
}
probe(.External(grDevices:::C_PDF, NULL))
"#;
    assert_eq!(
        PureSession::try_new()
            .expect("initialize session")
            .eval_output(code)
            .unwrap(),
        concat!(
            "ok\n",
            "postscript \n",
            "6 4 13 \n",
            "TRUE \n",
            "error|Incorrect number of arguments (1), expecting 19 for 'PostScript'\n",
            "ok\n",
            "pdf \n",
            "6 5 11 \n",
            "error|Incorrect number of arguments (1), expecting 23 for 'PDF'\n",
        )
    );
}

#[test]
fn vector_metrics_follow_device_families_kerning_and_restoration() {
    let code = r#"
p <- function(x) tryCatch(cat(paste(sprintf("%.12g",force(x)),collapse=","),"\n",sep=""),error=function(e)cat("error|",conditionMessage(e),"\n",sep=""))
report <- function(){
 p(strwidth(c("AV","iii","hello","Q\nZ"),"inches"))
 p(strheight(c("AV","iii","hello","Q\nZ"),"inches"))
 p(strwidth("AV","inches",family="Helvetica"))
 p(strwidth("AV","inches",family="Times"))
 p(strwidth("AV","inches",family="Courier"))
 p(strwidth("AV","inches",family="Japan1"))
 p(strwidth("AV"))
}
pdf(NULL,family="Times",useKerning=FALSE)
report()
f <- tempfile(fileext=".ps")
postscript(f,family="Courier",fonts="Helvetica",useKerning=FALSE)
report()
invisible(dev.off());unlink(f)
report()
invisible(dev.off())
pdf(NULL,family="Japan1")
report()
invisible(dev.off())
"#;
    assert_eq!(
        PureSession::try_new()
            .expect("initialize session")
            .eval_output(code)
            .unwrap(),
        concat!(
            "0.240666666667,0.139,0.333333333333,0.120333333333\n",
            "0.110333333333,0.110333333333,0.110333333333,0.310333333333\n",
            "0.222333333333\n",
            "0.240666666667\n",
            "0.2\n",
            "0.166666666667\n",
            "error|plot.new has not been called yet\n",
            "0.2,0.3,0.5,0.1\n",
            "0.0936666666667,0.0936666666667,0.0936666666667,0.293666666667\n",
            "0.222333333333\n",
            "error|family 'Times' not included in postscript() device\n",
            "0.2\n",
            "0.166666666667\n",
            "error|plot.new has not been called yet\n",
            "0.240666666667,0.139,0.333333333333,0.120333333333\n",
            "0.110333333333,0.110333333333,0.110333333333,0.310333333333\n",
            "0.222333333333\n",
            "0.240666666667\n",
            "0.2\n",
            "0.166666666667\n",
            "error|plot.new has not been called yet\n",
            "0.166666666667,0.25,0.416666666667,0.0833333333333\n",
            "0.146666666667,0.146666666667,0.146666666667,0.346666666667\n",
            "0.210666666667\n",
            "0.218166666667\n",
            "0.2\n",
            "0.166666666667\n",
            "error|plot.new has not been called yet\n",
        )
    );
}

#[test]
fn string_units_round_size_after_base_and_inline_cex() {
    let code = r#"
p <- function(x) tryCatch(cat(paste(sprintf("%.12g",force(x)),collapse=","),"\n",sep=""),error=function(e)cat("error|",conditionMessage(e),"\n",sep=""))
pdf(NULL,width=8,height=6)
p(strwidth("a"))
p(strwidth("a","figure"))
p(strwidth("a","inches"))
p(strheight(c("","a",NA,"abc\nabc"),"inches"))
par(cex=1.25,font=2)
p(strwidth("a","inches"))
p(strwidth("a","inches",cex=.5))
p(strwidth("a","inches",cex=1))
plot.new();plot.window(c(-1,1),c(1,10))
p(strwidth("a"))
p(strheight("a"))
p(strwidth("a","figure"))
p(strheight("a","figure"))
invisible(dev.off())
"#;
    assert_eq!(
        PureSession::try_new()
            .expect("initialize session")
            .eval_output(code)
            .unwrap(),
        concat!(
            "error|plot.new has not been called yet\n",
            "0.0115833333333\n",
            "0.0926666666667\n",
            "0.119666666667,0.119666666667,0,0.319666666667\n",
            "0.115833333333\n",
            "0.0617777777778\n",
            "0.115833333333\n",
            "0.0387906976744\n",
            "0.392959459459\n",
            "0.0144791666667\n",
            "0.0249305555556\n",
        )
    );
}

#[test]
fn registered_postscript_writes_both_declared_type1_families() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.enable_browser_files();
    session
        .eval_output(
            r#"
.External(grDevices:::C_PostScript, "families.ps","special","Courier","ISOLatin1.enc",
          "transparent","black",6,4,FALSE,13,TRUE,TRUE,FALSE,"","sample",
          {gc(); "Helvetica"},"srgb",TRUE,FALSE)
par(mar=rep(0,4))
plot.new()
text(.5,.25,"CCCC")
text(.5,.75,"HHHH",family="Helvetica")
invisible(dev.off())
"#,
        )
        .unwrap();
    let bytes = session.export_file("families.ps").unwrap();
    let ps = String::from_utf8_lossy(&bytes);
    assert!(ps.starts_with("%!PS-Adobe"));
    assert!(ps.contains("CCCC"));
    assert!(ps.contains("HHHH"));
    assert!(ps.contains("%%EOF"));
}
