#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn double_bracket_character_indices_and_exact_matching_follow_gnu() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"report <- function(label, f) {
  res <- tryCatch(list(kind = "value", value = f()), error = function(e) list(kind = "error", message = conditionMessage(e)))
  if (res$kind == "error") {
    cat(label, " ERROR ", res$message, "\n", sep = "")
  } else if (is.null(res$value)) {
    cat(label, " VALUE NULL\n", sep = "")
  } else {
    cat(label, " VALUE ", paste(deparse(res$value), collapse = " "), "\n", sep = "")
  }
}
av <- c(alpha = 1, alpine = 2, beta = 3)
l <- list(alpha = 1, alpine = 2, beta = 3)
weird <- c(1, 2, 3)
names(weird) <- c("", NA, "x")
weirdl <- list(1, 2, 3)
names(weirdl) <- c("", NA, "x")
report("av[[NA_character_]]", function() av[[NA_character_]])
report("l[[NA_character_]]", function() l[[NA_character_]])
report('av[[""]]', function() av[[""]])
report('l[[""]]', function() l[[""]])
report('weird[[""]]', function() weird[[""]])
report('weirdl[[""]]', function() weirdl[[""]])
report('weird[[NA_character_]]', function() weird[[NA_character_]])
report('weirdl[[NA_character_]]', function() weirdl[[NA_character_]])
report('l[["alpi"]]', function() l[["alpi"]])
report('l[["alpi", exact = FALSE]]', function() l[["alpi", exact = FALSE]])
report('av[["alpi", exact = FALSE]]', function() av[["alpi", exact = FALSE]])
report('l[["alp", exact = FALSE]]', function() l[["alp", exact = FALSE]])
report('av[["alp", exact = FALSE]]', function() av[["alp", exact = FALSE]])
report('l[["alp", TRUE]]', function() l[["alp", TRUE]])
report('l[["alp", exact = FALSE, exact = TRUE]]', function() l[["alp", exact = FALSE, exact = TRUE]])
"#,
        )
        .expect("double-bracket character-index probe");
    assert_eq!(
        output,
        concat!(
            "av[[NA_character_]] ERROR subscript out of bounds\n",
            "l[[NA_character_]] VALUE NULL\n",
            "av[[\"\"]] ERROR subscript out of bounds\n",
            "l[[\"\"]] VALUE NULL\n",
            "weird[[\"\"]] ERROR subscript out of bounds\n",
            "weirdl[[\"\"]] VALUE NULL\n",
            "weird[[NA_character_]] ERROR subscript out of bounds\n",
            "weirdl[[NA_character_]] VALUE NULL\n",
            "l[[\"alpi\"]] VALUE NULL\n",
            "l[[\"alpi\", exact = FALSE]] VALUE 2\n",
            "av[[\"alpi\", exact = FALSE]] VALUE 2\n",
            "l[[\"alp\", exact = FALSE]] VALUE NULL\n",
            "av[[\"alp\", exact = FALSE]] ERROR subscript out of bounds\n",
            "l[[\"alp\", TRUE]] ERROR incorrect number of subscripts\n",
            "l[[\"alp\", exact = FALSE, exact = TRUE]] ERROR incorrect number of subscripts\n",
        )
    );
}

#[test]
fn double_bracket_numeric_recursive_and_matrix_indices_follow_gnu() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"report <- function(label, f) {
  res <- tryCatch(list(kind = "value", value = f()), error = function(e) list(kind = "error", message = conditionMessage(e)))
  if (res$kind == "error") {
    cat(label, " ERROR ", res$message, "\n", sep = "")
  } else if (is.null(res$value)) {
    cat(label, " VALUE NULL\n", sep = "")
  } else {
    cat(label, " VALUE ", paste(deparse(res$value), collapse = " "), "\n", sep = "")
  }
}
a2 <- c(10, 20)
l2 <- list(10, 20)
nested <- list(a = list(b = 42), c = 3)
m <- matrix(1:6, 2, 3, dimnames = list(c("r1", "r2"), c("c1", "c2", "c3")))
report("a2[[-1]]", function() a2[[-1]])
report("a2[[-2L]]", function() a2[[-2L]])
report("a2[[-3]]", function() a2[[-3]])
report("a2[[-3L]]", function() a2[[-3L]])
report("a2[[0]]", function() a2[[0]])
report("a2[[NA_real_]]", function() a2[[NA_real_]])
report("l2[[NA_real_]]", function() l2[[NA_real_]])
report("l2[[integer(0)]]", function() l2[[integer(0)]])
report("nested[[c(\"a\", \"b\")]]", function() nested[[c("a", "b")]])
report("nested[[c(1, NA)]]", function() nested[[c(1, NA)]])
report("nested[[c(3, 1)]]", function() nested[[c(3, 1)]])
report("m[[2, 3]]", function() m[[2, 3]])
report('m[["r1", "c2"]]', function() m[["r1", "c2"]])
report('m[["", 1]]', function() m[["", 1]])
report("m[[1, 1, 1]]", function() m[[1, 1, 1]])
"#,
        )
        .expect("double-bracket numeric/recursive probe");
    assert_eq!(
        output,
        concat!(
            "a2[[-1]] VALUE 20\n",
            "a2[[-2L]] VALUE 10\n",
            "a2[[-3]] ERROR invalid negative subscript in get1index <real>\n",
            "a2[[-3L]] ERROR attempt to select more than one element in integerOneIndex\n",
            "a2[[0]] ERROR attempt to select less than one element in get1index <real>\n",
            "a2[[NA_real_]] ERROR subscript out of bounds\n",
            "l2[[NA_real_]] VALUE NULL\n",
            "l2[[integer(0)]] ERROR attempt to select less than one element in get1index\n",
            "nested[[c(\"a\", \"b\")]] VALUE 42\n",
            "nested[[c(1, NA)]] VALUE NULL\n",
            "nested[[c(3, 1)]] ERROR no such index at level 1\n\n",
            "m[[2, 3]] VALUE 6L\n",
            "m[[\"r1\", \"c2\"]] VALUE 3L\n",
            "m[[\"\", 1]] ERROR subscript out of bounds\n",
            "m[[1, 1, 1]] ERROR incorrect number of subscripts\n",
        )
    );
}

#[test]
fn empty_and_na_names_extend_through_character_replacement() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"report <- function(label, f) {
  res <- tryCatch(list(kind = "value", value = f()), error = function(e) list(kind = "error", message = conditionMessage(e)))
  if (res$kind == "error") {
    cat(label, " ERROR ", res$message, "\n", sep = "")
  } else {
    v <- res$value
    nm <- names(v)
    key <- "NULL"
    if (!is.null(nm)) {
      parts <- character(length(nm))
      for (i in seq_along(nm)) parts[i] <- if (is.na(nm[i])) "<NA>" else nm[i]
      key <- paste(parts, collapse = "|")
    }
    cat(label, " len=", length(v), " names=", key, "\n", sep = "")
  }
}
report('atomic [[""]]<-', function() { x <- structure(1:4, names = c(letters[1:3], "")); x[[""]] <- 5; x })
report('atomic [[NA]]<-', function() { x <- structure(1:4, names = c(letters[1:3], "")); x[[NA_character_]] <- 5; x })
report('atomic [""]<-', function() { x <- structure(1:4, names = c(letters[1:3], "")); x[""] <- 6; x })
report('atomic [NA]<-', function() { x <- structure(1:4, names = c(letters[1:3], "")); x[NA_character_] <- 6; x })
report('atomic NA-name match', function() { x <- c(1, 2, 3); names(x) <- c("", NA, "x"); x[[NA_character_]] <- 5; x })
report('list [[""]]<-', function() { x <- list(a = 1, b = 2, c = 3, 4); names(x)[4] <- ""; x[[""]] <- 5; x })
report('list [""]<-', function() { x <- list(a = 1, b = 2, c = 3, 4); names(x)[4] <- ""; x[""] <- 6; x })
report('atomic null replacement', function() { x <- c(a = 1, b = 2); x[["zz"]] <- NULL; x })
"#,
        )
        .expect("character replacement name-extension probe");
    assert_eq!(
        output,
        concat!(
            "atomic [[\"\"]]<- len=5 names=a|b|c||\n",
            "atomic [[NA]]<- len=5 names=a|b|c||<NA>\n",
            "atomic [\"\"]<- len=5 names=a|b|c||\n",
            "atomic [NA]<- len=5 names=a|b|c||<NA>\n",
            "atomic NA-name match len=3 names=|<NA>|x\n",
            "list [[\"\"]]<- len=5 names=a|b|c||\n",
            "list [\"\"]<- len=5 names=a|b|c||\n",
            "atomic null replacement ERROR replacement has length zero\n",
        )
    );
}

#[test]
fn vector_subset_drops_plain_class_but_factor_fallback_survives() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r#"x <- structure(c(a=1, b=2), class='foo')
stopifnot(is.null(attr(x[1], 'class')), identical(names(x[1]), 'a'))
pt <- structure(c(user.self=0, sys.self=0, elapsed=0, user.child=0, sys.child=0), class='proc_time')
stopifnot(is.null(attr(pt[1], 'class')), identical(names(pt[1]), 'user.self'))
f <- factor(c('a', 'b'))
stopifnot(is.factor(f[1]), identical(levels(f[1]), c('a', 'b')))
d <- as.Date('2020-01-01') + 0:2
stopifnot(inherits(d[1], 'Date'), inherits(d[[1]], 'Date'))
"#,
        )
        .expect("vector subset class-transfer regression");
}
