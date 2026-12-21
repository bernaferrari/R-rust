#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn as_list_closure_generic_lattice_follows_gnu() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(r#"cat('== generic ==\n')
cat('typeof', typeof(as.list), '\n')
cat('identical-generic', identical(as.list(as.list), alist(x = , ... = , UseMethod('as.list'))), '\n')
cat('identical-sum', identical(as.list(sum), list(NULL)), '\n')
cat('length-invisible', length(as.list(invisible)), '\n')
cat('== methods ==\n')
print(methods('as.list'))
cat('methods-class', paste(class(methods('as.list')), collapse=','), 'len', length(methods('as.list')), '\n')
cat('== default conversion ==\n')
showmeta <- function(label, z) {
  cat(label, 'len', length(z), 'names', if(is.null(names(z))) 'NULL' else paste(names(z), collapse=','), 'types', paste(vapply(z, typeof, ''), collapse=','), '\n')
}
showmeta('numeric', as.list(c(a=1,b=2)))
showmeta('language', as.list(quote(f(x,2))))
showmeta('pairlist', as.list(pairlist(a=1,b=2)))
showmeta('symbol', as.list(as.name('xyz')))
showmeta('expression', as.list(expression(a,b)))
cat('list-passthrough', identical(as.list(structure(list(1), names='a', class='plainlist')), structure(list(1), names='a', class='plainlist')), '\n')
cat('== function ==\n')
f <- function(x, y=2) x+y
z <- as.list(f)
cat('function len', length(z), 'names', paste(names(z), collapse=','), 'types', paste(vapply(z, typeof, ''), collapse=','), 'identical', identical(as.list(f), as.list(f)), '\n')
cat('== class methods ==\n')
fac <- factor(c('b','a','b'))
z <- as.list(fac)
cat('factor len', length(z), 'class1', paste(class(z[[1]]), collapse=','), 'values', paste(vapply(z, as.character, ''), collapse=','), '\n')
d <- as.Date('2024-01-01') + 0:1
z <- as.list(d)
cat('Date len', length(z), 'class1', paste(class(z[[1]]), collapse=','), 'values', paste(vapply(z, as.character, ''), collapse=','), '\n')
ct <- as.POSIXct(c('2024-01-01 10:00', '2024-01-02 11:00'), tz='UTC')
z <- as.list(ct)
cat('POSIXct len', length(z), 'class1', paste(class(z[[1]]), collapse=','), 'values', paste(vapply(z, as.character, ''), collapse='|'), '\n')
lt <- as.POSIXlt(ct)
z <- as.list(lt)
cat('POSIXlt len', length(z), 'class1', paste(class(z[[1]]), collapse=','), 'print1', as.character(z[[1]]), 'print2', as.character(z[[2]]), '\n')
dt <- as.difftime(c(1,2), units='days')
z <- as.list(dt)
cat('difftime len', length(z), 'class1', paste(class(z[[1]]), collapse=','), 'units', attr(z[[1]], 'units'), 'values', paste(vapply(z, as.numeric, numeric(1)), collapse=','), '\n')
df <- data.frame(a=1:2, b=c('x','y'))
z <- as.list(df)
cat('df len', length(z), 'names', paste(names(z), collapse=','), 'rownames-null', is.null(attr(z, 'row.names')), 'class-attr-null', is.null(attr(z, 'class')), '\n')
nv <- numeric_version(c('1.2','2.3'))
z <- as.list(nv)
cat('nv len', length(z), 'class1', paste(class(z[[1]]), collapse=','), 'values', paste(vapply(z, as.character, ''), collapse=','), '\n')
cat('== env2list ==\n')
nmc <- function(z) if(is.null(names(z))) 'NULL' else paste(names(z), collapse=',')
e <- new.env(); e$a <- 1; e$b <- 2; e$.hidden <- 3
cat('default', length(.Internal(env2list(e,FALSE,FALSE))), nmc(.Internal(env2list(e,FALSE,FALSE))), '\n')
cat('allnames', length(.Internal(env2list(e,TRUE,FALSE))), nmc(.Internal(env2list(e,TRUE,FALSE))), '\n')
cat('sorted', nmc(.Internal(env2list(e,TRUE,TRUE))), '\n')
cat('sorted-noall', nmc(.Internal(env2list(e,FALSE,TRUE))), '\n')
eempty <- new.env(); z <- .Internal(env2list(eempty,FALSE,FALSE))
cat('empty', length(z), is.null(names(z)), '\n')
e2 <- new.env(); e2$z <- 1; e2$a <- 2; e2$m <- 3; e2$.hidden <- 4
cat('zam-hidden', nmc(.Internal(env2list(e2,TRUE,FALSE))), '\n')
e3 <- new.env(); for (n in c('delta','alpha','charlie','bravo')) assign(n, 1, envir=e3)
cat('dacb', nmc(.Internal(env2list(e3,TRUE,FALSE))), '\n')
eh <- new.env(hash=FALSE); eh$z <- 1; eh$a <- 2; eh$m <- 3
cat('hashfalse', nmc(.Internal(env2list(eh,TRUE,FALSE))), '\n')
es <- new.env(size=5L); for (n in c('delta','alpha','charlie','bravo','eps','zeta')) assign(n, 1, envir=es)
cat('size5', nmc(.Internal(env2list(es,TRUE,FALSE))), '\n')
er <- new.env(); for (n in c('delta','alpha','charlie','bravo')) assign(n, 1, envir=er); rm('alpha', envir=er); assign('alpha', 2, envir=er)
cat('remove-reinsert', nmc(.Internal(env2list(er,TRUE,FALSE))), '\n')
eu <- new.env(); eu$a <- 1; eu$b <- 2; eu$a <- 3
cat('update', nmc(.Internal(env2list(eu,TRUE,FALSE))), eu$a, '\n')
el <- new.env(); for (i in 1:40) assign(paste0('v', i), i, envir=el)
cat('large40', nmc(.Internal(env2list(el,TRUE,FALSE))), '\n')
ea <- new.env()
unused <- makeActiveBinding('ab', function(v) 42, ea)
ea$plain <- 1
za <- .Internal(env2list(ea,FALSE,FALSE))
cat('active', length(za), nmc(za), za$ab, '\n')
ed <- new.env(); delayedAssign('lazy', 17, eval.env=ed, assign.env=ed); ed$plain <- 1
zd <- .Internal(env2list(ed,FALSE,FALSE))
cat('delayed', length(zd), nmc(zd), zd$lazy, '\n')
eo <- new.env(); eo$fun <- function(x) x; eo$env <- new.env(); eo$nil <- NULL; eo$sym <- as.name('x')
zo <- .Internal(env2list(eo,FALSE,FALSE))
cat('specials', length(zo), nmc(zo), paste(vapply(zo, typeof, ''), collapse=','), '\n')
cat('aslist-env-order', nmc(as.list(e2, all.names=TRUE)), '\n')
cat('== custom dispatch ==\n')
as.list.foo <- function(x, ...) 'custom-fired'
y <- structure(list(1,2), class='foo')
cat('custom', as.list(y), '\n')
"#)
        .expect("as.list lattice probe");
    assert_eq!(
        output,
        r#"== generic ==
typeof closure 
identical-generic TRUE 
identical-sum TRUE 
length-invisible 1 
== methods ==
 [1] as.list.data.frame      as.list.Date            as.list.default        
 [4] as.list.difftime        as.list.environment     as.list.factor         
 [7] as.list.function        as.list.numeric_version as.list.POSIXct        
[10] as.list.POSIXlt        
see '?methods' for accessing help and source code
methods-class MethodsFunction len 10 
== default conversion ==
numeric len 2 names a,b types double,double 
language len 3 names NULL types symbol,symbol,double 
pairlist len 2 names a,b types double,double 
symbol len 1 names NULL types symbol 
expression len 2 names NULL types symbol,symbol 
list-passthrough TRUE 
== function ==
function len 3 names x,y, types symbol,double,language identical TRUE 
== class methods ==
factor len 3 class1 factor values b,a,b 
Date len 2 class1 Date values 2024-01-01,2024-01-02 
POSIXct len 2 class1 POSIXct,POSIXt values 2024-01-01 10:00:00|2024-01-02 11:00:00 
POSIXlt len 2 class1 POSIXlt,POSIXt print1 2024-01-01 10:00:00 print2 2024-01-02 11:00:00 
difftime len 2 class1 difftime units days values 1,2 
df len 2 names a,b rownames-null TRUE class-attr-null TRUE 
nv len 2 class1 numeric_version values 1.2,2.3 
== env2list ==
default 2 a,b 
allnames 3 a,.hidden,b 
sorted .hidden,a,b 
sorted-noall a,b 
empty 0 TRUE 
zam-hidden z,a,.hidden,m 
dacb alpha,charlie,bravo,delta 
hashfalse m,a,z 
size5 zeta,eps,bravo,charlie,alpha,delta 
remove-reinsert alpha,charlie,bravo,delta 
update a,b 3 
large40 v14,v15,v16,v17,v18,v19,v20,v21,v1,v22,v2,v23,v3,v24,v4,v25,v5,v26,v6,v27,v7,v28,v8,v29,v9,v30,v31,v32,v33,v34,v35,v36,v37,v38,v39,v40,v10,v11,v12,v13 
active 2 plain,ab 42 
delayed 2 plain,lazy 17 
specials 4 env,sym,nil,fun environment,symbol,NULL,closure 
aslist-env-order z,a,.hidden,m 
== custom dispatch ==
custom custom-fired 
"#
    );
}

#[test]
fn atomic_list_and_expression_items_match_gnu() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"cat(identical(as.list(c(a=1L,b=NA_integer_)),list(a=1L,b=NA_integer_)),
    identical(as.list(c(TRUE,NA)),list(TRUE,NA)),
    identical(as.list(c("é",NA_character_)),list("é",NA_character_)),
    identical(as.list(as.raw(1:2)),list(as.raw(1),as.raw(2))),
    identical(as.list(c(1+2i,3+4i)),list(1+2i,3+4i)),
    identical(as.list(structure(c(a=1,b=2),class="foo")),list(a=1,b=2)),
    identical(as.vector(1:3,"expression"),expression(1L,2L,3L)),
    identical(as.list(integer(0)),list()),sep="|")
"#,
        )
        .unwrap();
    assert_eq!(output, "TRUE|TRUE|TRUE|TRUE|TRUE|TRUE|TRUE|TRUE");
}

#[test]
fn failed_expansion_preserves_the_session_and_input() {
    for nodes in [true, false] {
        let mut session = Session::try_new().expect("initialize session");
        session.eval_script("x <- numeric(10000)").unwrap();
        let reason = if nodes {
            session.heap.limits.node_cap = Some(session.heap.live_count() + 2000);
            "arena node limit exceeded"
        } else {
            session.heap.limits.memory_cap_bytes = Some(session.heap.payload_bytes() + 120000);
            "memory limit exceeded"
        };
        for code in ["as.list(x)", "as.vector(x, 'expression')"] {
            let error = session.eval_script(code).unwrap_err().to_string();
            assert!(error.contains(reason), "{error}");
            assert!(!session.heap.limits.node_cap_tripped);
            assert!(!session.heap.limits.memory_cap_tripped);
            assert_eq!(session.eval_script("length(x)").unwrap(), "[1] 10000\n");
        }
    }
}

#[test]
fn simple_list_version_constants_and_plain_version_info() {
    Session::try_new().expect("initialize session")
        .eval_script(
            r#"
stopifnot(identical("simple.list",class(R.version[1:7])),identical(version,R.version),
          identical(class(version[0]),"simple.list"),identical(R.version[["major"]],R.version$major),
          identical(names(R.version[c("major","minor")]), c("major","minor")))
print(R.version[c("major","minor")])
stopifnot(identical(unclass(R.version), R.Version()),!is.object(R.Version()))
"#,
        )
        .expect("simple list version constants and plain version info");
}
