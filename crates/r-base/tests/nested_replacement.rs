#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn nested_replacement_evaluation_order_and_matrix_margins_match_gnu() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r##"line <- function(...) cat(..., "\n", sep="")
x<-list(c(1L,2L)); events<-character(); i<-function(){events<<-c(events,'i');1L}; j<-function(){events<<-c(events,'j');2L}; rhs<-function(){events<<-c(events,'rhs');7L}; r<-withVisible(x[[i()]][j()]<-rhs()); line('shallow|',paste(events,collapse=','),'|',x[[1]][2],'|',r$value,'|',r$visible)
x<-list(list(c(1L,2L))); events<-character(); i<-function(){events<<-c(events,'i');1L}; j<-function(){events<<-c(events,'j');1L}; k<-function(){events<<-c(events,'k');2L}; rhs<-function(){events<<-c(events,'rhs');7L}; r<-withVisible(x[[i()]][[j()]][k()]<-rhs()); line('deep|',paste(events,collapse=','),'|',x[[1]][[1]][2],'|',r$value,'|',r$visible)
x<-list(list(a=c(1L,2L))); events<-character(); i<-function(){events<<-c(events,'i');1L}; rhs<-function(){events<<-c(events,'rhs');9L}; x[[i()]]$a[2]<-rhs(); line('mixed|',paste(events,collapse=','),'|',x[[1]]$a[2])
x<-list(c(1L,2L)); events<-character(); i<-function(){events<<-c(events,'i');1L}; rhs<-function(){events<<-c(events,'rhs');c('l','r')}; names(x[[i()]])<-rhs(); line('names|',paste(events,collapse=','),'|',paste(names(x[[1]]),collapse=','))
Cf<-matrix('',2L,2L); okP<-matrix(TRUE,2L,2L); Cf[okP][1L]<-'x'; line('coefmat-shape|',Cf[1,1],'|',Cf[2,1],'|',Cf[1,2])
x<-list(matrix(1:4,2L)); x[[1]][1,]<-c(9L,8L); line('margins|',paste(as.vector(x[[1]]),collapse=','))
x<-matrix(1:4,2L); x[]<-5L; line('empty-sub|',paste(as.vector(x),collapse=','))
x<-matrix(0L,2L,2L); x[1,1] <- x[1,2] <- 9L; line('chained|',paste(as.vector(x),collapse=','))
x<-list(); x$...<-9L; line('dots-dollar|',names(x)[1])
"##,
        )
        .expect("nested replacement ordering probe");
    assert_eq!(
        output,
        concat!(
            "shallow|rhs,i,j,i|7|7|FALSE\n",
            "deep|rhs,i,j,k,j,i|7|7|FALSE\n",
            "mixed|rhs,i,i|9\n",
            "names|rhs,i,i|l,r\n",
            "coefmat-shape|x||\n",
            "margins|9,2,8,4\n",
            "empty-sub|5,5,5,5\n",
            "chained|9,0,9,0\n",
            "dots-dollar|...\n",
        )
    );
}

#[test]
fn nested_replacement_preserves_tmp_and_rhs_promise_shapes() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r##"x<-list(c(1L,2L));events<-character()
i<-function(){events<<-c(events,'i');1L}
j<-function(){events<<-c(events,'j');2L}
rhs<-function(){events<<-c(events,'rhs');7L}
`[[`<-function(x,which){events<<-c(events,'get');.subset2(x,which)}
`[<-`<-function(x,where,value){events<<-c(events,paste0('inner:',deparse(substitute(x)),':',paste(deparse(substitute(value)),collapse=' ')));.Primitive('[<-')(x,where,value=value)}
`[[<-`<-function(x,which,value){events<<-c(events,paste0('outer:',deparse(substitute(x)),':',paste(deparse(substitute(value)),collapse=' ')));.Primitive('[[<-')(x,which,value=value)}
x[[which=i()]][where=j()]<-rhs()
cat(paste(events,collapse='|'), "\n", sep='')
cat('tmp-exists:', exists('*tmp*'), "\n", sep='')
`*tmp*`<-42
x[[1]][1]<-8L
cat('tmp-restored:', get('*tmp*'), ':', x[[1]][1], "\n", sep='')
"##,
        )
        .expect("replacement promise shape probe");
    assert_eq!(
        output,
        concat!(
            "rhs|get|i|inner:*tmp*:rhs()|j|outer:*tmp*:*vtmp*|i\n",
            "tmp-exists:FALSE\n",
            "tmp-restored:42:8\n",
        )
    );
}

#[test]
fn nested_replacement_closure_superassignment_and_invalid_forms_match_gnu() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r##"line <- function(...) cat(..., "\n", sep='')
x<-c(1,2)
f<-function(){ x[1]<-9; 'done' }
r<-f(); line('ensure-local|',r,'|',paste(x,collapse=','))
x<-list(c(1,2))
f<-function(){ x<-list(c(5,6)); x[[1]][2]<<-9; 'done' }
r<-f(); line('super-shadow|',r,'|',paste(x[[1]],collapse=','))
show <- function(label, expr) { tryCatch(eval(expr), error=function(e) line(label,'|',conditionMessage(e))) }
show('zeroarg', quote(f()[1] <- 3))
show('constantbase', quote(f(1)[1] <- 3))
show('constanttop', quote((1)[1] <- 3))
"##,
        )
        .expect("replacement closure/error probe");
    assert_eq!(
        output,
        concat!(
            "ensure-local|done|1,2\n",
            "super-shadow|done|1,9\n",
            "zeroarg|invalid (NULL) left side of assignment\n",
            "constantbase|target of assignment expands to non-language object\n",
            "constanttop|target of assignment expands to non-language object\n",
        )
    );
}

#[test]
fn unary_not_preserves_matrix_attributes_for_coefficient_masks() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r##"xm <- matrix(1:4, 2)
ok <- !is.na(xm)
cat(paste(dim(ok), collapse=','), "\n", sep='')
ok[, 1] <- FALSE
cat(paste(as.vector(ok), collapse=','), "\n", sep='')
"##,
        )
        .expect("unary not attribute probe");
    assert_eq!(output, "2,2\nFALSE,FALSE,TRUE,TRUE\n");
}

#[test]
fn missing_positions_require_scalar_replacements_on_every_margin() {
    r_base::session::Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
for (i in list(c(1, NA, 3, 4), c(1L,NA_integer_), c(TRUE,NA,FALSE,FALSE),
               c(1,NaN), c(0L,NA_integer_,2L))) {
    x <- 1:4
    m <- matrix(x,4L)
    a <- array(x,c(4L,1L,1L))
    err <- "NAs are not allowed in subscripted assignments"
    stopifnot(identical(tryCatch(x[i] <- 5:6,error=conditionMessage),err),
              identical(tryCatch(m[i,] <- 5:6,error=conditionMessage),err),
              identical(tryCatch(a[i,,] <- 5:6,error=conditionMessage),err),
              identical(x,1:4), identical(as.vector(m),x), identical(as.vector(a),x))
    x[i] <- 9L
    m[i,] <- 9L
    a[i,,] <- 9L
    stopifnot(identical(x,as.vector(m)), identical(x,as.vector(a)))

}
bad <- c(-1L,NA_integer_)
stopifnot(identical(tryCatch(x[bad] <- 8L,error=conditionMessage),
                    "only 0's may be mixed with negative subscripts"))
 "#,
        )
        .expect("missing subscript assignments must be atomic");
}
