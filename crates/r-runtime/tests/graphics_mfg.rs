use r_runtime::embed::PureSession;

// Captured from the pinned GNU Rscript --vanilla with
// pdf(NULL, width=640/72, height=480/72). The split also exercises
// the persistent graphics state across independent evaluations.
fn check_transcript(script: &str, expected: &str) -> Result<(), String> {
    let mut session = PureSession::try_new().map_err(|err| err.to_string())?;
    let mut output = String::new();
    for part in script.split("# boundary") {
        output.push_str(&session.eval_output(part)?);
    }
    assert_eq!(output, expected);
    Ok(())
}

#[test]
fn explicit_mfg_then_drawing_advances_exactly_once() {
    let script = r#"emit <- function(tag) cat(tag, "|", paste(par("mfg"), collapse=","), "|", par("new"), "|", par("page"), "\n", sep="")
par(mar=rep(0,4)); par(GRID=c(2,3)); emit("start")
par(mfg=c(2,2)); emit("selected")
par(new=FALSE); emit("pending")
tryCatch(par(mfg=c(1,4)), error=function(e) cat("invalid|",conditionMessage(e),"\n",sep=""))
emit("preserved")
plot.new(); emit("first")
plot.new(); emit("overlay")
par(new=FALSE)
for(i in 1:6) { plot.new(); emit(paste0("step",i)) }
# boundary
par(mfg=c(2,2)); emit("selected-again")
plot.new(); emit("explicit")
par(new=FALSE); plot.new(); emit("after")
par(mfg=c(2,3)); emit("final")
par(new=FALSE); emit("wrapping")
plot.new(); emit("wrapped")
plot(1:2, axes=FALSE, ann=FALSE); emit("ordinary")
plot(1:2, axes=FALSE, ann=FALSE); emit("ordinary-2")
par(mfg=c(1,1)); plot(1:2,axes=FALSE,ann=FALSE); emit("explicit-high")
plot(1:2,axes=FALSE,ann=FALSE); emit("after-high")
par(mfg=c(2,3)); plot(1:2,type="b"); emit("full-last")
plot(1:2,type="n",axes=FALSE,ann=FALSE); emit("full-wrap")
par(mfg=c(2,1)); plot.new(); plot.window(c(0,1),c(0,1)); emit("window")
points(0.5,0.5); lines(0:1,0:1); emit("drawn")
plot.new(); emit("after-draw")
"#;
    check_transcript(
        &script.replace("GRID", "mfrow"),
        r#"start|2,3,2,3|FALSE|TRUE
selected|2,2,2,3|TRUE|TRUE
pending|2,2,2,3|TRUE|TRUE
invalid|parameter "j" in "mfg" is out of range
preserved|2,2,2,3|TRUE|TRUE
first|1,1,2,3|TRUE|FALSE
overlay|1,1,2,3|TRUE|FALSE
step1|1,2,2,3|FALSE|FALSE
step2|1,3,2,3|FALSE|FALSE
step3|2,1,2,3|FALSE|FALSE
step4|2,2,2,3|FALSE|FALSE
step5|2,3,2,3|FALSE|TRUE
step6|1,1,2,3|FALSE|FALSE
selected-again|2,2,2,3|TRUE|FALSE
explicit|2,2,2,3|TRUE|FALSE
after|2,3,2,3|FALSE|TRUE
final|2,3,2,3|TRUE|FALSE
wrapping|2,3,2,3|FALSE|TRUE
wrapped|1,1,2,3|FALSE|FALSE
ordinary|1,2,2,3|FALSE|FALSE
ordinary-2|1,3,2,3|FALSE|FALSE
explicit-high|1,1,2,3|FALSE|FALSE
after-high|1,2,2,3|FALSE|FALSE
full-last|2,3,2,3|FALSE|TRUE
full-wrap|1,1,2,3|FALSE|FALSE
window|2,1,2,3|TRUE|FALSE
drawn|2,1,2,3|FALSE|FALSE
after-draw|2,2,2,3|FALSE|FALSE
"#,
    )
    .expect("run graphics probe");
    check_transcript(
        &script.replace("GRID", "mfcol"),
        r#"start|2,3,2,3|FALSE|TRUE
selected|2,2,2,3|TRUE|TRUE
pending|2,2,2,3|TRUE|TRUE
invalid|parameter "j" in "mfg" is out of range
preserved|2,2,2,3|TRUE|TRUE
first|1,1,2,3|TRUE|FALSE
overlay|1,1,2,3|TRUE|FALSE
step1|2,1,2,3|FALSE|FALSE
step2|1,2,2,3|FALSE|FALSE
step3|2,2,2,3|FALSE|FALSE
step4|1,3,2,3|FALSE|FALSE
step5|2,3,2,3|FALSE|TRUE
step6|1,1,2,3|FALSE|FALSE
selected-again|2,2,2,3|TRUE|FALSE
explicit|2,2,2,3|TRUE|FALSE
after|1,3,2,3|FALSE|FALSE
final|2,3,2,3|TRUE|FALSE
wrapping|2,3,2,3|FALSE|TRUE
wrapped|1,1,2,3|FALSE|FALSE
ordinary|2,1,2,3|FALSE|FALSE
ordinary-2|1,2,2,3|FALSE|FALSE
explicit-high|1,1,2,3|FALSE|FALSE
after-high|2,1,2,3|FALSE|FALSE
full-last|2,3,2,3|FALSE|TRUE
full-wrap|1,1,2,3|FALSE|FALSE
window|2,1,2,3|TRUE|FALSE
drawn|2,1,2,3|FALSE|FALSE
after-draw|1,2,2,3|FALSE|FALSE
"#,
    )
    .expect("run graphics probe");
}

#[test]
fn base_drawing_consumes_new_only_on_graphics_mode_entry() {
    check_transcript(
        r#"par(mar=rep(0,4), oma=rep(1,4)); plot.new()
probe <- function(expr) {
  par(new=TRUE)
  label <- deparse(substitute(expr))
  result <- tryCatch({force(expr); "ok"},error=function(e) conditionMessage(e))
  cat(label,"|", result, "|", par("new"), "\n",sep="")
}
probe(plot.new())
probe(plot.window(c(0,1),c(0,1)))
probe(plot(1:2, type="n", axes=FALSE, ann=FALSE))
probe(plot(1:2, axes=FALSE, ann=FALSE))
probe(points(1,1))
probe(points(numeric(),numeric()))
probe(points(NA_real_,NA_real_))
probe(lines(1:2))
probe(lines(1,1))
probe(lines(numeric(),numeric()))
probe(axis(1))
probe(axis(1,at=numeric()))
probe(title())
probe(title("x"))
probe(mtext("x"))
probe(mtext("x",outer=TRUE))
probe(text(0,0,"x"))
probe(segments(0,0,1,1))
probe(rect(0,0,1,1))
probe(box())
probe(abline(h=1))
probe(arrows(0,0,1,1))
probe(polygon(c(0,.5,1),c(0,.5,0)))
probe(rasterImage(matrix("black",1,1),0,0,1,1))
probe(axis(1,xaxt="n"))
probe(axis(1,tick=FALSE,labels=FALSE))
probe(mtext(""))
probe(mtext("a",3,0,TRUE))
probe(mtext("a",outer=c(TRUE,FALSE)))
probe(mtext("a",outer=NA))
probe(mtext("a",outer=logical()))
probe(abline())
probe(abline(h=NA_real_))
probe(abline(v=numeric()))
probe(abline(c(0,1)))
probe(abline(1))
probe(abline(1,numeric()))
probe(plot(1:2,type="z",axes=FALSE,ann=FALSE))
probe(polygon(numeric(),numeric()))
probe(segments(numeric(),numeric(),numeric(),numeric()))
probe(arrows(numeric(),numeric(),numeric(),numeric()))
probe(rect(numeric(),numeric(),numeric(),numeric()))
# boundary
par(new=TRUE)
plot(1:2,type="n",axes=FALSE,ann=FALSE,
     panel.first=cat("first|",par("new"),"\n",sep=""),
     panel.last=cat("last|",par("new"),"\n",sep=""))
probe(rect(0,numeric(),1,1))
probe(segments(0,0,numeric(),1))
probe(arrows(numeric(),0,1,1))
probe(points(0,0))
"#,
        r#"plot.new()|ok|TRUE
plot.window(c(0, 1), c(0, 1))|ok|TRUE
plot(1:2, type = "n", axes = FALSE, ann = FALSE)|ok|FALSE
plot(1:2, axes = FALSE, ann = FALSE)|ok|FALSE
points(1, 1)|ok|FALSE
points(numeric(), numeric())|ok|FALSE
points(NA_real_, NA_real_)|ok|FALSE
lines(1:2)|ok|FALSE
lines(1, 1)|ok|FALSE
lines(numeric(), numeric())|ok|FALSE
axis(1)|ok|FALSE
axis(1, at = numeric())|ok|TRUE
title()|ok|FALSE
title("x")|ok|FALSE
mtext("x")|ok|FALSE
mtext("x", outer = TRUE)|ok|TRUE
text(0, 0, "x")|ok|FALSE
segments(0, 0, 1, 1)|ok|FALSE
rect(0, 0, 1, 1)|ok|FALSE
box()|ok|FALSE
abline(h = 1)|ok|FALSE
arrows(0, 0, 1, 1)|ok|FALSE
polygon(c(0, 0.5, 1), c(0, 0.5, 0))|ok|FALSE
rasterImage(matrix("black", 1, 1), 0, 0, 1, 1)|ok|FALSE
axis(1, xaxt = "n")|ok|TRUE
axis(1, tick = FALSE, labels = FALSE)|ok|FALSE
mtext("")|ok|FALSE
mtext("a", 3, 0, TRUE)|ok|TRUE
mtext("a", outer = c(TRUE, FALSE))|ok|FALSE
mtext("a", outer = NA)|ok|FALSE
mtext("a", outer = logical())|zero-length 'outer' specified|TRUE
abline()|ok|TRUE
abline(h = NA_real_)|ok|FALSE
abline(v = numeric())|ok|FALSE
abline(c(0, 1))|ok|FALSE
abline(1)|invalid a=, b= specification|TRUE
abline(1, numeric())|'a' and 'b' must be finite|TRUE
plot(1:2, type = "z", axes = FALSE, ann = FALSE)|invalid plot type 'z'|TRUE
polygon(numeric(), numeric())|ok|FALSE
segments(numeric(), numeric(), numeric(), numeric())|ok|TRUE
arrows(numeric(), numeric(), numeric(), numeric())|ok|TRUE
rect(numeric(), numeric(), numeric(), numeric())|ok|TRUE
first|TRUE
last|FALSE
rect(0, numeric(), 1, 1)|cannot mix zero-length and non-zero-length coordinates|TRUE
segments(0, 0, numeric(), 1)|cannot mix zero-length and non-zero-length coordinates|TRUE
arrows(numeric(), 0, 1, 1)|cannot mix zero-length and non-zero-length coordinates|TRUE
points(0, 0)|ok|FALSE
"#,
    )
    .expect("run graphics probe");
}
