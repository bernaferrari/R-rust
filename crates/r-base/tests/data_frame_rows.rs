#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn compact_row_names_compare_by_length_not_automatic_sign() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        a <- data.frame(x=1:5)
        b <- a
        attr(b,"row.names") <- c(NA_integer_,5L)
        stopifnot(identical(a,b), identical(b,a))
        attr(b,"row.names") <- c(NA_integer_,4L)
        stopifnot(!identical(a,b))
        attr(b,"row.names") <- c("1","2","3","4","5")
        stopifnot(!identical(a,b))
        attr(b,"row.names") <- c(1L,2L,3L,4L,6L)
        stopifnot(!identical(a,b))
    "#,
        )
        .unwrap();
}

#[test]
fn frame_duplicates_compare_typed_rows_in_both_directions() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        Sys.setenv(TZ="Australia/Melbourne")
        x <- as.POSIXct(paste0("2013-04-06 ", 13:17, ":00:00"), tz="UTC")
        attr(x,"tzone") <- ""
        dates <- as.POSIXct(x, tz="Australia/Melbourne")
        df <- data.frame(x=c(.3+.6, .9), y=1)
        for (d in list(df, df[,"x",drop=FALSE], data.frame(x=c("\r","\r\r"), y=c("\r\r","\r")),
                       data.frame(x=dates,y=1), data.frame(a=1:3,b=1:3))) {
            stopifnot(identical(duplicated(d),rep(FALSE,nrow(d))),
                      identical(anyDuplicated(d),0L), identical(unique(d),d))
        }
        d <- data.frame(f=gl(3,5),i=1:3)
        stopifnot(identical(which(duplicated(d)), c(4:5,9:10,14:15)),
                  identical(anyDuplicated(d),4L), identical(anyDuplicated(d[1:3,]),0L),
                  identical(anyDuplicated(d,fromLast=TRUE),12L),
                  identical(which(duplicated(d,fromLast=TRUE)),c(1:2,6:7,11:12)))
        x <- data.frame(x=I(list(1L,1,1L,NULL,NULL)), y=1L)
        stopifnot(identical(anyDuplicated(x),3L), identical(anyDuplicated(x,fromLast=TRUE),4L),
                  identical(row.names(unique(x)), c("1","2","4")))
        z <- d[,FALSE]
        stopifnot(identical(duplicated(z), c(FALSE,rep(TRUE,14))),
                  identical(anyDuplicated(z),0L), identical(nrow(unique(z)),1L))
    "#,
        )
        .unwrap();
}

#[test]
fn names_replacement_drops_label_attributes_without_modifying_the_input() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        labels <- structure(c("A",NA), names=c("i","j"), other=1L)
        x <- 1:2
        names(x) <- labels
        stopifnot(identical(names(x), c("A", NA_character_)),
                  identical(names(labels), c("i","j")))
        attr(x, "names") <- labels
        stopifnot(identical(names(x), labels), identical(attr(labels,"other"),1L))
    "#,
        )
        .unwrap();
}

#[test]
fn one_dimensional_arrays_supply_vector_columns_and_row_labels() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
a <- array(1:3,3,dimnames=list(letters[1:3]))
attr(a,"foo") <- "x"
for (x in list(data.frame(a), as.data.frame(a), data.frame(z=a))) {
    stopifnot(identical(x[[1]],1:3),identical(rownames(x),letters[1:3]))
}
stopifnot(identical(dim(data.frame(z=I(a))$z),3L))
df <- data.frame(u=1:10,v=2:11,z=array(1,10,dimnames=list(1:10)))
fit <- glm(v ~ u+offset(log(z)),data=df,family=poisson)
stopifnot(identical(fit$offset,rep(0,10)),identical(rownames(fit$model),as.character(1:10)))
"#,
        )
        .expect("one dimensional arrays supply vector columns and row labels");
}

#[test]
fn strings_as_factors_applies_to_character_components() {
    Session::try_new().expect("initialize session")
        .eval_script(
            r#"
a <- c("b","a","b",NA_character_)
m <- cbind(first=a,second=rev(a))
df <- data.frame(a)
v <- array(a,4)
x <- data.frame(a,m,list(nested=a),stringsAsFactors=TRUE)
stopifnot(identical(names(x),c("a","first","second","nested")),
          all(vapply(x,is.factor,TRUE)), identical(x$a,factor(a)),identical(x$second,factor(rev(a))),
          identical(as.data.frame(list(a=a),stringsAsFactors=TRUE)$a,factor(a)),
          identical(as.data.frame(a,stringsAsFactors=TRUE)$a,factor(a)),
          is.character(data.frame(df, stringsAsFactors=TRUE)$a),
          inherits(data.frame(a=I(a),stringsAsFactors=TRUE)$a,"AsIs"),
          is.character(data.frame(v,stringsAsFactors=TRUE)$v),
          is.character(as.data.frame(list(a=a))$a))
"#,
        )
        .expect("strings as factors applies to character components");
}
