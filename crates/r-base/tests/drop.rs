#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn drop_dimnames_and_scalar_names_follow_gnu() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"enc <- function(v) {
  if (is.null(v)) return("NULL")
  if (!length(v)) return(paste0("len0:", paste(class(v), collapse=",")))
  parts <- character(length(v))
  for (i in seq_along(v)) {
    one <- v[i]
    parts[i] <- if (is.na(one)) "NA" else as.character(one)
  }
  paste(parts, collapse="|")
}
show <- function(label, x) {
  cat(label, ": len=", length(x), " dim=", enc(dim(x)), " names=", enc(names(x)), "\n", sep="")
  dn <- dimnames(x)
  if (is.null(dn)) {
    cat(label, " dimnames=NULL\n", sep="")
  } else {
    cat(label, " dimnames.names=", enc(names(dn)), "\n", sep="")
    for (i in seq_along(dn)) cat(label, " dimnames[", i, "]=", enc(dn[[i]]), "\n", sep="")
  }
}
x0 <- matrix(1:4, 4, 1, dimnames=list(letters[1:4], NULL))
show("drop x0", drop(x0))
y <- x0[1,,drop=FALSE]
show("drop x0[1,,drop=FALSE]", drop(y))
show("x0[1,]", x0[1,])
for (cfg in c("none","row","col","both","nulls")) {
  m <- matrix(1, 1, 1)
  if (cfg == "row") dimnames(m) <- list("a", NULL)
  if (cfg == "col") dimnames(m) <- list(NULL, "b")
  if (cfg == "both") dimnames(m) <- list("a", "b")
  if (cfg == "nulls") dimnames(m) <- list(NULL, NULL)
  show(paste("drop 1x1", cfg), drop(m))
}
a <- array(1:6, c(1,2,3), dimnames=list("r", c("c1","c2"), c("z1","z2","z3")))
show("drop array allnames", drop(a))
a <- array(1:6, c(1,2,3), dimnames=list("r", NULL, NULL))
show("drop array dropped-only", drop(a))
a <- array(1:2, c(1,1,2), dimnames=list("r", "c", c("z1","z2")))
show("drop array vector", drop(a))
a <- array(1:6, c(1,2,3), dimnames=list(NULL, c("c1","c2"), NULL))
dn <- dimnames(a); names(dn) <- c("rowdn","coldn","laydn"); dimnames(a) <- dn
show("drop array named-dimnames", drop(a))
z <- array(1:4, c(4,1))
names(z) <- LETTERS[1:4]
show("drop clears names", drop(z))
z <- matrix(numeric(0), 0, 1, dimnames=list(character(0), NULL))
show("drop 0x1", drop(z))
a <- array(1:6, c(1,2,3))
dim(a) <- structure(c(1,2,3), names=c('one','two','three'))
cat("dim names after drop=", enc(names(dim(drop(a)))), "\n", sep="")
"#,
        )
        .expect("drop dimnames probe");
    assert_eq!(
        output,
        concat!(
            "drop x0: len=4 dim=NULL names=a|b|c|d\n",
            "drop x0 dimnames=NULL\n",
            "drop x0[1,,drop=FALSE]: len=1 dim=NULL names=a\n",
            "drop x0[1,,drop=FALSE] dimnames=NULL\n",
            "x0[1,]: len=1 dim=NULL names=a\n",
            "x0[1,] dimnames=NULL\n",
            "drop 1x1 none: len=1 dim=NULL names=NULL\n",
            "drop 1x1 none dimnames=NULL\n",
            "drop 1x1 row: len=1 dim=NULL names=a\n",
            "drop 1x1 row dimnames=NULL\n",
            "drop 1x1 col: len=1 dim=NULL names=b\n",
            "drop 1x1 col dimnames=NULL\n",
            "drop 1x1 both: len=1 dim=NULL names=NULL\n",
            "drop 1x1 both dimnames=NULL\n",
            "drop 1x1 nulls: len=1 dim=NULL names=NULL\n",
            "drop 1x1 nulls dimnames=NULL\n",
            "drop array allnames: len=6 dim=2|3 names=NULL\n",
            "drop array allnames dimnames.names=NULL\n",
            "drop array allnames dimnames[1]=c1|c2\n",
            "drop array allnames dimnames[2]=z1|z2|z3\n",
            "drop array dropped-only: len=6 dim=2|3 names=NULL\n",
            "drop array dropped-only dimnames=NULL\n",
            "drop array vector: len=2 dim=NULL names=z1|z2\n",
            "drop array vector dimnames=NULL\n",
            "drop array named-dimnames: len=6 dim=2|3 names=NULL\n",
            "drop array named-dimnames dimnames.names=coldn|laydn\n",
            "drop array named-dimnames dimnames[1]=c1|c2\n",
            "drop array named-dimnames dimnames[2]=NULL\n",
            "drop clears names: len=4 dim=NULL names=NULL\n",
            "drop clears names dimnames=NULL\n",
            "drop 0x1: len=0 dim=NULL names=NULL\n",
            "drop 0x1 dimnames=NULL\n",
            "dim names after drop=two|three\n",
        )
    );
}
