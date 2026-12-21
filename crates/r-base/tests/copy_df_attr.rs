#![forbid(unsafe_code)]

use r_base::session::Session;

fn check(code: &str) -> Result<(), r_base::session::BootstrapError> {
    for portable in [false, true] {
        let mut s = Session::try_new()?;
        s.heap.io.browser_files_enabled = portable;
        let res = s.eval_script(code);
        assert!(res.is_ok(), "portable={portable}: {res:?}");
    }
    Ok(())
}

#[test]
fn copy_df_attr_preserves_source_and_replaces_target_attributes_and_s4_flag() {
    check(
        r#"
        stopifnot("copyDFattr" %in% .Internal(builtins(TRUE)))
        msg <- tryCatch(.Internal(copyDFattr(1)), error=conditionMessage)
        stopifnot(identical(msg,"1 argument passed to .Internal(copyDFattr) which requires 2"))
        x <- data.frame(a=1:3,b=4:6)
        attr(x, "env") <- new.env()
        x <- .Internal(setS4Object(x,TRUE,0L))
        out <- list(5L,6L)
        attr(out,"omit") <- 8L
        y <- .Internal(copyDFattr(x,{gc();out}))
        stopifnot(isS4(y),is.object(y),identical(attributes(y),attributes(x)),
                  identical(attributes(y),attributes(out)),
                  identical(.row_names_info(y,0L), c(NA_integer_,-3L)),
                  identical(attr(x,"env"),attr(y,"env")))
        names(y) <- c("a","other")
        stopifnot(identical(names(x), c("a","b")), identical(names(out),names(x)))
        z <- .Internal(copyDFattr(list(),y))
        stopifnot(!isS4(z), !is.object(z),is.null(attributes(z)),is.null(attributes(y)))
    "#,
    )
    .expect("initialize session");
}

#[test]
fn stock_data_frame_method_handles_indices_dropping_conditions_and_dispatch() {
    check(
        r#"
        df <- data.frame(a=1:3,b=4:6,row.names=c("abc","def","xyz"))
        attr(df,"custom") <- "yes"
        stopifnot(identical(names(df[c("a","a")]), c("a","a.1")),
                  identical(row.names(df[1]), row.names(df)), is.null(attr(df[1],"custom")),
                  identical(df[,2],4:6), is.data.frame(df[,2,drop=FALSE]),
                  is.list(df[1,,drop=TRUE]), !is.data.frame(df[1,,drop=TRUE]),
                  identical(df[c("ab","xy"),"a"], c(1L,3L)),
                  identical(attr(df[1,],"custom"), "yes"),
                  identical(row.names(df[c(3,3,NA),]),c("xyz","xyz.1","NA")),
                  identical(.subset(df,1), list(a=1:3)),
                  identical(df[matrix(c(1,2),ncol=2)],4L),
                  is.null(df[2,"z"]))
        e <- tryCatch(df[,"z"],error=identity)
        stopifnot(identical(conditionMessage(e),"undefined columns selected"),
                  identical(conditionCall(e),quote(`[.data.frame`(df,,"z"))))
        e <- tryCatch(df[3],error=identity)
        stopifnot(identical(conditionCall(e),quote(`[.data.frame`(df,3))))
        e <- tryCatch(df[-1:2,],error=identity)
        stopifnot(identical(conditionMessage(e),"only 0's may be mixed with negative subscripts"),
                  identical(conditionCall(e),quote(xj[i])))
        stopifnot(identical(list(a=1L,b=2L)[2],list(b=2L)))
        `[.custom` <- function(x,...) 81L
        class(df) <- c("custom", "data.frame")
        stopifnot(identical(df[2,],81L))
        `[.custom` <- function(x,...) NextMethod()
        stopifnot(identical(class(df[2,]),class(df)),identical(df[1][[1]],1:3))
    "#,
    )
    .expect("initialize session");
}

#[test]
fn double_bracket_data_frame_replacement_uses_row_then_column() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
stopifnot(women[[2, 1]] == women[2, 1])
women[[2, 1]] <- 77
stopifnot(women[2, 1] == 77)
df <- data.frame(x=1:3,y=letters[1:3],row.names=c("a","b","c"))
df[["b", "y"]] <- "changed"
df[["d", "x"]] <- 9L
stopifnot(identical(df$x, c(1:3, 9L)), identical(df$y, c("a","changed","c",NA_character_)),
          identical(rownames(df), letters[1:4]))
df[[3]] <- 1:2
stopifnot(identical(df$V3, rep(1:2, 2)))
df[[3]] <- NULL
stopifnot(identical(names(df), c("x","y")))
stopifnot(inherits(try(df[[1, "bad"]] <- 0, silent=TRUE), "try-error"),
          inherits(try(df[[1:2, 2]] <- 0, silent=TRUE), "try-error"))
"#,
        )
        .expect("double bracket data frame replacement uses row then column");
}

#[test]
fn data_frame_replacement_uses_class_dimensions_and_length() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
testdata <- data.frame(a=1:2, b = c(TRUE, NA))
td <- strptime(c("31121991", "31121992"), "%d%m%Y")
testdata[["a"]] <- td
stopifnot(identical(testdata$a,td), NROW(td)==2L, NCOL(td)==1L)
length.zz <- function(x) 3L
shape <- structure(list(w=1:3),class="zz")
stopifnot(NROW(shape)==3L, NCOL(shape)==1L)
dim.zz <- function(x) c(5L, 2L)
stopifnot(NROW(shape)==5L, NCOL(shape)==2L)
stopifnot(NROW(data.frame(row.names=1:3))==3L, NCOL(NULL)==0L)
"#,
        )
        .expect("data frame replacement uses class dimensions and length");
}
