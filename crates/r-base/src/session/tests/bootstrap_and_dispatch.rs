use super::*;

#[test]
fn abort_restart_unwinds_without_signalling_an_error_and_leaves_session_usable() {
    let mut session = Session::try_new().expect("initialize session");
    for invocation in [
        r#"try(invokeRestart("abort"), silent = TRUE)"#,
        r#"tryInvokeRestart("abort")"#,
        r#"invokeRestart(findRestart("abort"))"#,
    ] {
        let full = session.eval_full(&format!(
            r#"tryCatch(withRestarts({invocation}, retry=identity),
                      condition=function(c) cat("caught"),
                      finally=cat("cleanup"))
                   cat("after")"#
        ));
        assert_eq!(full.output, "cleanup");
        assert!(full.error.is_some());
        assert_eq!(
            session.eval_script("length(computeRestarts())").unwrap(),
            "[1] 1\n"
        );
    }
}

#[test]
fn restart_order_handler_scope_and_registration_rollback() {
    let mut session = Session::try_new().expect("initialize session");
    let full = session.eval_full(
        r#"
            withRestarts(invokeRestart("first"),
                first=function() invokeRestart("second", 23), second=identity)
            tryCatch(withRestarts(NULL, leaked=identity, fail=stop("spec")),
                     error=function(e) NULL)
            stopifnot(is.null(findRestart("leaked")))
            r <- findRestart("abort")
            stopifnot(isRestart(r), identical(unclass(r), list("abort", NULL)),
                      is.null(restartDescription(r)))
        "#,
    );
    assert!(full.error.is_none(), "{}", full.output);
    assert!(full.output.starts_with("[1] 23\n"), "{}", full.output);
}

#[test]
fn embedded_base_assignments_are_installed() {
    use r_core::{env, object::RObject, parser::parse_native_expressions};

    let mut session = Session::try_new().expect("initialize session");
    let namespace = session.heap.packages.base_namespace_id.unwrap();
    let (_, source) = crate::assets::namespace_sources()
        .find(|(name, _)| *name == "base")
        .unwrap();
    let assignments = super::with_bootstrap_stack(|| {
        parse_native_expressions(&source, &mut session.heap, &mut session.interner)
    })
    .expect("embedded base source must parse");
    let heap = &session.heap;
    let mut missing = Vec::new();
    let mut checked = 0;
    for mut expr in assignments {
        // Chained assignments install every left-hand symbol.
        while let Some(RObject::Language { car, cdr, .. }) = heap.object(expr) {
            let Some(RObject::Symbol { name, .. }) = heap.object(*car) else {
                break;
            };
            if !matches!(session.interner.symbol_name(*name), "<-" | "=") {
                break;
            }
            let Some(RObject::Pairlist { car, cdr, .. }) = heap.object(*cdr) else {
                break;
            };
            if let Some(RObject::Symbol { name, .. }) = heap.object(*car) {
                checked += 1;
                if env::lookup_in_frame(heap, namespace, *name).is_none() {
                    missing.push(session.interner.symbol_name(*name));
                }
            }
            let Some(RObject::Pairlist { car, .. }) = heap.object(*cdr) else {
                break;
            };
            expr = *car;
        }
    }
    assert!(checked > 0, "no base assignments found");
    assert!(missing.is_empty(), "unbound base definitions: {missing:?}");
}

#[test]
fn lazy_stats_overlays_stay_light_and_force_cleanly() {
    use r_core::{env, object::RObject};

    let mut session = Session::try_new().expect("initialize session");
    assert!(
        crate::assets::STATS_LAZY_BINDINGS.len() >= 400,
        "expected >=400 lazy stats overlays, got {}",
        crate::assets::STATS_LAZY_BINDINGS.len()
    );
    // Keeping stats overlays lazy saves >100k startup Ncells so heavy S4
    // browser sessions fit comfortably within the 500,000-node budget.
    let startup_live = session.heap.live_count();
    assert!(
        startup_live < 200_000,
        "startup live Ncells unexpectedly high: {startup_live}"
    );
    let stats_ns = session.heap.packages.package_registry["stats"];
    for &(name, _, _) in crate::assets::STATS_LAZY_BINDINGS {
        let sym = session.interner.intern_symbol(name);
        let binding = env::lookup_in_frame(&session.heap, stats_ns, sym)
            .unwrap_or_else(|| panic!("missing lazy stats binding '{name}'"));
        let forced =
            r_core::eval::force_if_promise(&mut session.heap, &mut session.interner, binding.value)
                .unwrap_or_else(|err| {
                    panic!("failed forcing lazy stats binding '{name}': {err:?}")
                });
        assert!(
            matches!(session.heap.object(forced), Some(RObject::Closure { .. })),
            "expected closure for lazy stats binding '{name}'"
        );
    }
}

#[test]
fn dataset_attachment_shares_the_namespace_promise() {
    use r_core::{env, id::ValueId, object::RObject};

    let mut session = Session::try_new().expect("initialize session");
    let symbol = session.interner.intern_symbol("iris");
    let runtime = &session.heap.packages.namespace_runtime["datasets"];
    let binding = |frame| {
        env::lookup_in_frame(&session.heap, frame, symbol)
            .unwrap()
            .value
    };
    let promise = binding(runtime.lazydata_env.unwrap());
    assert_eq!(promise, binding(runtime.attached_env.unwrap()));
    let cached = |session: &Session| match session.heap.object(promise) {
        Some(RObject::Promise { value, .. }) => *value,
        _ => panic!("expected a lazy dataset"),
    };
    assert_eq!(cached(&session), ValueId::UNBOUND);
    session
        .eval_script("stopifnot(nrow(datasets::iris) == 150L)")
        .unwrap();
    let original = cached(&session);
    assert_ne!(original, ValueId::UNBOUND);
    session
        .eval_script("iris[1,1] <- -1; stopifnot(datasets::iris[1,1] == 5.1)")
        .unwrap();
    assert_eq!(cached(&session), original);
}

/// GNU collates the public assign() wrapper before zzz.R, so zzz.R's
/// prototype tables are populated through that wrapper; do_args then
/// uses `.ArgsEnv`/`.GenericArgsEnv` for primitive formals and gives
/// the display shell R_GlobalEnv as its environment.
#[test]
fn primitive_args_prototypes_are_populated_and_visible_to_args() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r#"
stopifnot(identical(length(ls(base::.ArgsEnv, all.names=TRUE)), 87L))
stopifnot(identical(length(ls(base::.GenericArgsEnv, all.names=TRUE)), 99L))
stopifnot(exists('UseMethod', envir=base::.ArgsEnv, inherits=FALSE))
stopifnot(exists('sum', envir=base::.GenericArgsEnv, inherits=FALSE))
stopifnot(identical(names(formals(args(base::sum))), c('...', 'na.rm')))
stopifnot(identical(names(formals(args(base::length))), 'x'))
stopifnot(identical(names(formals(args(base::c))), '...'))
stopifnot(identical(environment(args(base::sum)), globalenv()))
"#,
        )
        .expect("primitive args prototype regression");
}

#[test]
fn ifelse_forces_only_selected_branches_and_keeps_test_attributes() {
    let mut session = Session::try_new().expect("initialize session");
    let full = session.eval_full(
        r#"
stopifnot(identical(ifelse(TRUE, 3L, stop("unused")), 3L),
          identical(ifelse(FALSE, stop("unused"), "selected"), "selected"),
          identical(ifelse(NA, stop("unused"), stop("unused")), NA),
          identical(ifelse(logical(), stop("unused"), stop("unused")), logical()),
          identical(ifelse(c(a = TRUE, b = NA, c = FALSE), 1L, 2L),
                    c(a = 1L, b = NA_integer_, c = 2L)))
"#,
    );
    assert_eq!(full.error, None);
}

#[test]
fn parentheses_make_assignment_and_invisible_values_visible() {
    let mut session = Session::try_new().expect("initialize session");
    let full = session.eval_full("(x <- 42L); (invisible(x)); { invisible(x) }");
    assert_eq!(full.error, None);
    assert_eq!(full.stdout, "[1] 42\n[1] 42\n");
    assert!(!full.visible);
}

/// GNU seeds the complete parse-retention option family before user
/// code runs: parse data defaults TRUE, the package knobs follow their
/// exact "yes" environment flags, and restoring options() never turns
/// a previously absent value into an attempted mandatory-option delete.
#[test]
fn startup_parse_option_family_restoration_regression() {
    {
        let session = Session::try_new().expect("initialize session");
        let logical_option = |name: &str| {
            session
                .heap
                .eval
                .options
                .iter()
                .find(|(key, _)| key == name)
                .and_then(|(_, value)| match session.heap.object(*value) {
                    Some(r_core::object::RObject::Logical(values)) => {
                        values.first().map(|value| *value != 0)
                    }
                    _ => None,
                })
        };
        assert_eq!(logical_option("keep.source"), Some(false));
        assert_eq!(
            logical_option("keep.source.pkgs"),
            Some(super::startup_env_flag("R_KEEP_PKG_SOURCE"))
        );
        assert_eq!(logical_option("keep.parse.data"), Some(true));
        assert_eq!(
            logical_option("keep.parse.data.pkgs"),
            Some(super::startup_env_flag("R_KEEP_PKG_PARSE_DATA"))
        );
    }

    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
for (nm in c('keep.source', 'keep.source.pkgs', 'keep.parse.data', 'keep.parse.data.pkgs'))
    stopifnot(is.logical(getOption(nm)), length(getOption(nm)) == 1L)
op <- options(keep.source=TRUE,
              keep.source.pkgs=!getOption('keep.source.pkgs'),
              keep.parse.data=FALSE,
              keep.parse.data.pkgs=!getOption('keep.parse.data.pkgs'))
stopifnot(identical(op$keep.source, FALSE), identical(op$keep.parse.data, TRUE))
stopifnot(identical(getOption('keep.parse.data'), FALSE))
options(op)
stopifnot(identical(getOption('keep.source'), FALSE),
          identical(getOption('keep.parse.data'), TRUE),
          identical(getOption('keep.source.pkgs'), op$keep.source.pkgs),
          identical(getOption('keep.parse.data.pkgs'), op$keep.parse.data.pkgs))
"#;
    session
        .eval_script(script)
        .expect("startup parse option restoration regression");
}

/// GNU's UseMethod rematching exactly — the method re-matches the
/// caller's original arguments in supplied order with original tags,
/// the generic's locals never leaking and every argument evaluating
/// exactly once through the shared promise objects.
#[test]
fn usemethod_forwards_supplied_arguments_exactly() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
g <- function(x, b=5, k=2, ...) { unused_local <- 17; UseMethod('g') }
g.foo <- function(object,b=10,k=11,...) c(b,k,length(list(...)))
i<-0L
f<-function(){i<<-i+1L; structure(1,class='foo')}
stopifnot(identical(as.numeric(g(f(),k=4)),c(10,4,0)),i==1L,identical(as.numeric(g(f(),6,9,z=1)),c(6,9,1)),i==2L)
`[.foo` <- function(x,i,...) 7
stopifnot(f()[stop('unused')] == 7, i==3L)
"#;
    session
        .eval_script(script)
        .expect("supplied forwarding regression");
}

/// GNU GetObject reads the original promargs pairlist, never the
/// generic frame's current bindings: assignment before UseMethod changes
/// neither the dispatch object nor the arguments rematched into the
/// method, while ordinary locals still do not forward.
#[test]
fn usemethod_dispatch_ignores_generic_frame_mutation() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
g <- function(x, y=2, ...) { x <- 99; y <- 98; z <- 97; UseMethod('g') }
g.foo <- function(object, y=10, z=20, ...) c(object, y, z)
stopifnot(identical(g(structure(1, class='foo'), y=3), c(1, 3, 20)))
h <- function(a, ...) { a <- 99; UseMethod('h') }
h.foo <- function(object, ...) object
stopifnot(identical(h(structure(1, class='foo')), structure(1, class='foo')))
"#;
    session
        .eval_script(script)
        .expect("UseMethod original-promargs regression");
}

/// GNU do_usemethod is NORET after successful dispatch: the method's
/// value unwinds the generic activation directly, statements after
/// UseMethod never execute even when the call is nested in control
/// forms, method visibility survives, and both generic and method
/// on.exit chains run in unwinding order. Oracle probe:
/// /tmp/rport-r18-usemethod-oracle-probe.R.
#[test]
fn usemethod_method_return_is_nonlocal_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
trace <- character()
f <- function(x) { trace <<- c(trace, 'generic-before'); UseMethod('f'); trace <<- c(trace, 'generic-after'); 'generic-value' }
f.a <- function(x) { trace <<- c(trace, 'method'); 'method-value' }
stopifnot(identical(f(structure(1, class='a')), 'method-value'),
          identical(trace, c('generic-before', 'method')))
trace <- character()
g <- function(x) { trace <<- c(trace,'before'); if (TRUE) { UseMethod('g') }; trace <<- c(trace,'after'); 'generic' }
g.a <- function(x) { trace <<- c(trace,'method'); 'method' }
stopifnot(identical(g(structure(1, class='a')), 'method'),
          identical(trace, c('before', 'method')))
h <- function(x) { UseMethod('h'); 'generic-visible-tail' }
h.a <- function(x) invisible('hidden-method')
vis <- withVisible(h(structure(1, class='a')))
stopifnot(identical(vis$value, 'hidden-method'), identical(vis$visible, FALSE))
trace <- character()
x <- function(v) { on.exit(trace <<- c(trace,'generic-exit')); UseMethod('x'); trace <<- c(trace,'after') }
x.a <- function(v) { on.exit(trace <<- c(trace,'method-exit')); trace <<- c(trace,'method-body'); 'ok' }
stopifnot(identical(x(structure(1,class='a')), 'ok'),
          identical(trace, c('method-body', 'method-exit', 'generic-exit')))
"#;
    session
        .eval_script(script)
        .expect("UseMethod nonlocal-return regression");
}

/// GNU's internally generic logical/vector coercions exactly: factors
/// decode through their logical level labels, attributes stay stripped
/// in the primitive fallback, and user as.logical methods return their
/// verbatim object. Oracle probe: /tmp/rport-r18-factor-coercion-oracle.R.
#[test]
fn factor_logical_coercion_internal_dispatch_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
x <- factor(c('FALSE','TRUE','maybe',NA))
expected <- c(FALSE, TRUE, NA, NA)
stopifnot(identical(as.logical(x), expected),
          identical(as.vector(x, 'logical'), expected),
          identical(as.logical(ordered(c('FALSE','TRUE'))), c(FALSE, TRUE)))
xn <- factor(c(a='FALSE',b='TRUE'), levels=c('FALSE','TRUE'))
stopifnot(identical(as.logical(xn), c(FALSE, TRUE)), is.null(names(as.logical(xn))))
as.logical.keep <- function(x, ...) structure(TRUE, names='method', note=9L)
ans <- as.logical(structure('tRuE', class='keep'))
stopifnot(identical(names(ans), 'method'), identical(attr(ans, 'note'), 9L))
i <- 0L
side <- function() { i <<- i + 1L; structure('TRUE', class='missing-method-class') }
stopifnot(identical(as.logical(side()), TRUE), i == 1L)
"#;
    session
        .eval_script(script)
        .expect("factor logical coercion regression");
}

/// GNU's 2.12.0 `[[<-.factor` behavior exactly: character labels match
/// back to integer codes before the classless single-element write,
/// factor replacement values decode through their own levels, invalid
/// labels warn and become missing, and names/levels/class restore.
/// Oracle probe: /private/tmp/rport-regtests1b-r19-artifacts/probes/
/// factor_replace_lattice_probe.R.
#[test]
fn factor_double_bracket_replacement_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
z0 <- z <- factor(c('Two','Two','Three'), levels=c('One','Two','Three'))
names(z0) <- names(z) <- c('p','q','r')
z[[2]] <- 'One'
stopifnot(typeof(z) == 'integer', identical(as.integer(unclass(z)), c(2L,1L,3L)),
          identical(levels(z), c('One','Two','Three')), identical(names(z), c('p','q','r')))
z[[2]] <- 'Two'
stopifnot(identical(z, z0))
z[[2]] <- factor('One', levels=c('One','Two'))
stopifnot(identical(as.integer(unclass(z)), c(2L,1L,3L)))
warn <- NULL
w <- withCallingHandlers({
  zz <- z0
  zz[[2]] <- 'bad'
  zz
}, warning=function(w) { warn <<- conditionMessage(w); invokeRestart('muffleWarning') })
stopifnot(identical(as.integer(unclass(w)), c(2L,NA_integer_,3L)),
          identical(warn, 'invalid factor level, NA generated'))
"#;
    session
        .eval_script(script)
        .expect("factor double-bracket replacement GNU oracle regression");
}

/// GNU native-byte concatenation and useBytes substitution exactly:
/// ASCII padding around unknown-marked invalid bytes concatenates
/// byte-wise without U+FFFD laundering, and literal byte substitution
/// preserves the surviving bytes and unknown encoding. Oracle probes:
/// /tmp/rport-r18-encoding-steps.R and summary-names-probe.R.
#[test]
fn invalid_native_bytes_survive_paste_and_usebytes_gsub_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
x <- '\xca'
p <- paste0('     ', x)
stopifnot(identical(charToRaw(p), as.raw(c(0x20,0x20,0x20,0x20,0x20,0xca))),
          identical(Encoding(p), 'unknown'))
g <- gsub(' ', '', p, useBytes=TRUE)
stopifnot(identical(charToRaw(g), charToRaw(x)), identical(g, x),
          identical(Encoding(g), 'unknown'))
stopifnot(identical(sub('a', '\\U', 'a', useBytes=TRUE), 'U'),
          identical(sub('a', '\\Ufoo', 'a', useBytes=TRUE), 'Ufoo'),
          identical(sub('a', '\\Ufoo', 'a', fixed=TRUE, useBytes=TRUE), '\\Ufoo'),
          identical(sub('a', 'x\\', 'a', fixed=TRUE, useBytes=TRUE), 'x\\'),
          identical(sub('a', '\\Ufoo', 'a', perl=TRUE, useBytes=TRUE), 'foo'))
u8 <- rawToChar(as.raw(c(195L, 169L))); Encoding(u8) <- 'UTF-8'
native <- u8; Encoding(native) <- 'unknown'
lat1 <- rawToChar(as.raw(233L)); Encoding(lat1) <- 'latin1'
mixed <- paste(native, lat1)
stopifnot(identical(charToRaw(mixed), as.raw(c(195L, 169L, 32L, 195L, 169L))),
          identical(Encoding(mixed), 'unknown'))
DF <- data.frame(a = 1:3, b = 4:6)
nm <- names(DF) <- c('\xca', '\xcb')
cn <- gsub(' ', '', colnames(summary(DF)), useBytes = TRUE)
stopifnot(identical(cn, nm))
"#;
    session
        .eval_script(script)
        .expect("invalid native-byte paste/gsub regression");
}

/// GNU unlist copies character CHARSXPs rather than decoding them, so
/// invalid unknown-marked native bytes and per-element encoding marks
/// survive flattening. Byte-oriented POSIX substitution scans the same
/// bytes: anchored padding removal, captures, classes, alternation,
/// repetition, dot-newline matching, and empty-pattern insertion all
/// agree with the oracle while preserving the unknown output mark.
/// Oracle probes: /private/tmp/rport-regtests1b-r19-artifacts/probes/
/// unlist_encoding_probe.R and posix_usebytes_probe.R.
#[test]
fn invalid_native_bytes_survive_unlist_and_posix_usebytes_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
x <- '\xca'
y <- '\xcb'
u <- unlist(list(x, y))
stopifnot(identical(u, c(x, y)), identical(Encoding(u), c('unknown', 'unknown')))
p <- paste0('  ', x, 'ab ab')
strip <- gsub('^ +', '', p, useBytes = TRUE)
stopifnot(identical(charToRaw(strip), as.raw(c(0xca, 0x61, 0x62, 0x20, 0x61, 0x62))),
          identical(Encoding(strip), 'unknown'))
stopifnot(identical(sub('(a)(b)', '\\2\\1', 'zabz', useBytes = TRUE), 'zbaz'),
          identical(sub('a.b', 'X', 'a\nb', useBytes = TRUE), 'X'),
          identical(gsub('', 'x', 'abc', useBytes = TRUE), 'xaxbxcx'))
nm <- c(x, y)
plain <- data.frame(a = 1:3, b = 4:6)
names(plain) <- nm
m <- as.matrix(plain)
stopifnot(identical(colnames(m), nm))
DF <- data.frame(a = 1:3, m = I(m))
cn <- gsub(' ', '', colnames(summary(DF)), useBytes = TRUE)
stopifnot(identical(cn, c('a', paste('m.', nm, sep = '', collapse = ''))))
"#;
    session
        .eval_script(script)
        .expect("invalid native-byte unlist/POSIX useBytes regression");
}

/// GNU's octmode/hexmode bitwise behavior exactly: Ops dispatch reaches
/// the base methods even over zero-length operands, character operands
/// parse through strtoi in the mode base, bitw* answers integer(0) for
/// empty inputs, and every method result preserves the mode class.
/// Oracle probe: pinned R bac583951b728e97b9786804d3b4081f0fe18df5,
/// /tmp/rport-r18-oracle-octmine.R.
#[test]
fn octmode_hexmode_bitwise_dispatch_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
o0 <- as.octmode(integer(0))
stopifnot(identical(o0, o0 & '400'), identical(o0, '400' & o0),
          identical(o0, o0 | '400'), identical(o0, !o0))
on <- as.octmode(c(8L, 511L, NA_integer_))
stopifnot(identical(on & '400', as.octmode(c(0L, 256L, NA_integer_))),
          identical(on | '400', as.octmode(c(264L, 511L, NA_integer_))),
          identical(!on, as.octmode(c(-9L, -512L, NA_integer_))))
h0 <- as.hexmode(integer(0))
stopifnot(identical(h0, h0 & 'ff'), identical(h0, !h0))
hn <- as.hexmode(c(16L, 255L, NA_integer_))
stopifnot(identical(hn & 'ff', as.hexmode(c(16L, 255L, NA_integer_))),
          identical(!as.hexmode(16L), as.hexmode(-17L)))
stopifnot(identical(bitwAnd(integer(0), 1L), integer(0)),
          identical(bitwAnd(c(8L, 511L, NA_integer_, -1L), 256L),
                    c(0L, 256L, NA_integer_, 256L)),
          identical(bitwOr(c(8L, 511L, NA_integer_, -1L), 256L),
                    c(264L, 511L, NA_integer_, -1L)),
          identical(bitwXor(c(8L, 511L, NA_integer_, -1L), 256L),
                    c(264L, 255L, NA_integer_, -257L)),
          identical(bitwNot(c(0L, 8L, NA_integer_, -1L)),
                    c(-1L, -9L, NA_integer_, 0L)),
          identical(bitwShiftL(c(1L, NA_integer_), c(0L, 31L, 2L)),
                    c(1L, NA_integer_, 4L)),
          identical(bitwShiftR(-1L, 1L), 2147483647L))
stopifnot(identical(strtoi(character(0), 8L), integer(0)),
          identical(strtoi(c('0','7','10','400','777','8','',NA,' 400','400 ','+400','-400','0x10','010'), 8L),
                    c(0L,7L,8L,256L,511L,NA_integer_,NA_integer_,NA_integer_,256L,NA_integer_,256L,-256L,NA_integer_,8L)),
          identical(strtoi(c('0','f','ff','0xff','g',' ff','ff ','+ff','-ff'), 16L),
                    c(0L,15L,255L,255L,NA_integer_,255L,NA_integer_,255L,-255L)))
"#;
    session
        .eval_script(script)
        .expect("octmode/hexmode bitwise regression");
}

/// GNU's warning-condition newline discipline exactly — mathlib
/// warnings carry no trailing newline inside conditionMessage; the
/// data-frame column arrangement unnames atomic columns at every
/// length; non-Euclidean cmdscale answers GNU's additive constant
/// exactly through the faer eigen path.
#[test]
fn warning_newline_unname_and_cmdscale_add_constant() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
q <- c(0, 2.5e-312, 1.6e-310, 8e-311, 0.5, 1, NA_real_)
w <- tryCatch(pbeta(q, 1e-15, 1), warning=function(w) w)
msg <- conditionMessage(w)
stopifnot(substr(msg, nchar(msg), nchar(msg)) != "\n")
df <- data.frame(x = 1:6)
df$y <- c(a=10, b=20, c=30, d=40, e=50, f=60)
stopifnot(is.null(names(df$y)), identical(as.numeric(df$y), c(10,20,30,40,50,60)))
df$z <- c(p=1, q=2)
stopifnot(is.null(names(df$z)), identical(as.numeric(df$z), c(1,2,1,2,1,2)))
inner <- data.frame(a=1:2, b=3:4)
err <- tryCatch({ df$w <- inner; "no error" }, error=function(e) conditionMessage(e))
stopifnot(err == "replacement has 2 rows, data has 6")
m <- matrix(c(0,1,2,5, 1,0,1,2, 2,1,0,1, 5,2,1,0), 4)
c2 <- cmdscale(as.dist(m), k = 2, eig = TRUE, add = TRUE)
stopifnot(abs(c2$ac - 2*sqrt(2)) < 1e-6)
e <- eigen(matrix(c(0,-1,1,0),2), symmetric=FALSE)
stopifnot(is.complex(e$values), abs(Mod(e$values[1]) - 1) < 1e-12)
A <- matrix(c(2,1,1,3,0,1,4,2,1),3)
e3 <- eigen(A, symmetric=FALSE)
stopifnot(max(abs(A %*% e3$vectors - e3$vectors %*% diag(e3$values))) < 1e-9)
"#;
    session
        .eval_script(script)
        .expect("warning/unname/cmdscale regression");
}

#[test]
fn srcref_spans_keep_flag_and_mlm_data_env() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
e <- parse(text='\tβ <- 3;  v', keep.source=TRUE)
refs <- attr(e, "srcref")
stopifnot(identical(as.integer(refs[[1]]), c(1L,2L,1L,8L,9L,14L,1L,1L)))
stopifnot(identical(as.integer(refs[[2]]), c(1L,12L,1L,12L,18L,18L,1L,1L)))
stopifnot(identical(as.integer(attr(e, "wholeSrcref")), c(1L,0L,2L,0L,0L,0L,1L,2L)))
sf <- attr(e, "srcfile")
stopifnot(identical(class(sf), c("srcfilecopy", "srcfile")))
stopifnot(identical(parent.env(sf), emptyenv()))
stopifnot(is.null(attr(parse(text='a', keep.source=FALSE), "srcref")))
stopifnot(is.null(attr(parse(text='a'), "srcref")))
b <- parse(text='{\n  aa\n}', keep.source=TRUE)[[1]]
srb <- attr(b, "srcref")
stopifnot(length(srb) == 2, identical(as.integer(srb[[1]]), c(1L,1L,1L,1L,1L,1L,1L,1L)))
stopifnot(identical(as.integer(srb[[2]]), c(2L,3L,2L,4L,3L,4L,2L,2L)))
e1 <- parse(text='x\ny\nz', n=1, keep.source=TRUE)
stopifnot(length(e1) == 1)
stopifnot(identical(as.integer(attr(parse(text='x<-ββ', keep.source=TRUE), 'srcref')[[1]]), c(1L,1L,1L,7L,1L,5L,1L,1L)))
y1 <- c(1, 2, 3, 4, 5, 6)
y2 <- c(2, 3, 2, 5, 6, 7)
g <- factor(c("a", "a", "a", "b", "b", "b"))
m <- manova(cbind(y1, y2) ~ g)
stopifnot(identical(class(m), c("manova", "maov", "aov", "mlm", "lm")))
stopifnot(all(round(as.vector(coef(m)), 4) == c(2, 3, 2.3333, 3.6667)))
stopifnot(identical(dim(coef(m)), c(2L, 2L)), m$rank == 2L, m$df.residual == 4L)
d <- data.frame(yy1 = 1:6, yy2 = 7:12, gg = factor(rep(c("a","b"), each=3)))
md <- manova(cbind(yy1, yy2) ~ gg, data = d)
stopifnot(inherits(md, "manova"), nrow(md$model) == 6, identical(dim(coef(md)), c(2L, 2L)))
err <- tryCatch(manova(y1 ~ g), error=function(e) conditionMessage(e))
stopifnot(err == "need multiple responses")
x1 <- c(1,2,3,4); x2 <- x1 * 2
mm <- lm(cbind(c(1,2,3,4), c(5,4,3,2)) ~ x1 + x2)
stopifnot(inherits(mm, "mlm"), sum(is.na(coef(mm))) == 2)
stopifnot(identical(as.integer(attr(parse(text='a; b; c', n=1, keep.source=TRUE), 'wholeSrcref')), c(1L,0L,1L,2L,0L,2L,1L,1L)))
stopifnot(identical(as.integer(attr(parse(text='a; b; c', n=2, keep.source=TRUE), 'wholeSrcref')), c(1L,0L,1L,5L,0L,5L,1L,1L)))
stopifnot(identical(as.integer(attr(parse(text='a\n\n\nb', n=1, keep.source=TRUE), 'wholeSrcref')), c(1L,0L,2L,0L,0L,0L,1L,2L)))
stopifnot(length(parse(text='a;b;c', n=-1, keep.source=TRUE)) == 3)
stopifnot(length(parse(text='a;b', n=NA, keep.source=TRUE)) == 2)
e0 <- parse(text='a', n=0, keep.source=TRUE)
stopifnot(length(e0) == 0, is.null(attr(e0, 'wholeSrcref')))
cr <- parse(text='a\r\nb', keep.source=TRUE)
stopifnot(identical(as.integer(attr(cr, 'srcref')[[2]]), c(2L,1L,2L,1L,1L,1L,2L,2L)))
ew <- parse(text='  \n ', keep.source=TRUE)
stopifnot(length(ew) == 0, length(attr(ew, 'srcref')) == 0, !is.null(attr(ew, 'wholeSrcref')))
stopifnot(is.null(attr(parse(text='a', keep.source=TRUE, srcfile=NULL), 'srcref')))
cc_err <- tryCatch(complete.cases(1:3, 1:2), error=function(e) conditionMessage(e))
stopifnot(cc_err == "not all arguments have the same length")
stopifnot(identical(complete.cases(c(1,NA,3)), c(TRUE,FALSE,TRUE)))
um <- lm(matrix(c(1:6, 2:7), 6, 2) ~ factor(rep(c("a","b"), each=3)))
stopifnot(is.null(colnames(coef(um))))
"#;
    session.eval_script(script).expect("srcref/mlm regression");
}

/// GNU's nlm admission and derivative contract exactly — nonfinite
/// parameters reject before the objective runs, analytic derivatives
/// must hold shape on every evaluation once armed, oversized problems
/// reject at admission, and the spline backends validate their knots
/// rather than panic. match.arg reads the true caller closure through
/// UseMethod and nested wrappers exactly as the oracle arranges.
#[test]
fn nlm_admission_derivative_contract_and_spline_validation() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
quad <- nlm(function(x) (x-3)^2 + 1, 0, hessian=TRUE)
stopifnot(abs(quad$estimate - 3) < 1e-6, abs(quad$minimum - 1) < 1e-9, quad$code == 1L)
stopifnot(identical(dim(quad$hessian), c(1L,1L)))
unb <- nlm(function(x) -x, 0, stepmax=3)
stopifnot(unb$estimate == 16, unb$minimum == -16, unb$code == 5L, unb$iterations == 6L)
e1 <- tryCatch(nlm(function(x) (x-3)^2, c(0, NA)), error=function(e) conditionMessage(e))
stopifnot(e1 == "missing value in parameter")
e2 <- tryCatch(nlm(function(x) (x-3)^2, c(0, Inf)), error=function(e) conditionMessage(e))
stopifnot(e2 == "missing value in parameter")
e3 <- tryCatch(nlm(function(x) sum(x^2), rep(0, 20000)), error=function(e) conditionMessage(e))
stopifnot(e3 == "dimensions too large in nlm")
shrink <- function(x) {
    if (x[1] == 0) structure((x-3)^2 + 1, gradient = 2*(x-3))
    else (x-3)^2 + 1
}
e4 <- tryCatch(nlm(shrink, 0), error=function(e) conditionMessage(e))
stopifnot(e4 == "invalid gradient length in 'nlm' optimizer")
shrink2 <- function(x) {
    if (x[1] == 0) structure((x-3)^2 + 1, gradient = 2*(x-3))
    else structure((x-3)^2 + 1, gradient = c(2*(x-3), 0))
}
e5 <- tryCatch(nlm(shrink2, 0), error=function(e) conditionMessage(e))
stopifnot(e5 == "invalid gradient length in 'nlm' optimizer")
stopifnot(identical(nlm(function(x) (x-3)^2 + 1, 0L)$code, quad$code))
serr1 <- tryCatch(stats:::.spline_eval(c(0,0,1,1), c(1), 0.5, 0L), error=function(e) conditionMessage(e))
stopifnot(grepl("knot", serr1))
serr2 <- tryCatch(stats:::.spline_eval(c(0,0,0,0,0.5,1,1,1,1), rep(1,5), 0.5, -1L), error=function(e) conditionMessage(e))
stopifnot(grepl("non-negative", serr2))
nanv <- stats:::.spline_eval(c(0,0,0,0,0.5,1,1,1,1), rep(1,5), NA_real_, 0L)
stopifnot(is.nan(nanv))
x <- c(0,1,1,2,4,6,8,10); y <- c(2,1,4,0,5,2,3,1); w <- c(1,2,1,2,3,1,1,2)
f <- smooth.spline(x, y, w, spar=.6)
stopifnot(abs(f$y[1] - 1.8004739) < 1e-6, abs(f$df - 2.439225) < 1e-4)
p <- predict(f, c(0.5, 3))
stopifnot(abs(p$y[1] - 1.9362833) < 1e-6, abs(p$y[2] - 2.6121667) < 1e-6)
pe <- predict(f, c(-2, 12))
stopifnot(abs(pe$y[1] - 1.257512) < 1e-5)
pd <- predict(f, c(0.5, 3), deriv=1)
stopifnot(abs(pd$y[1] - 0.27189009) < 1e-6)
t1 <- tryCatch(smooth.spline(1:3, 1:3), error=function(e) conditionMessage(e))
stopifnot(t1 == "need at least four unique 'x' values")
inner <- function(type = c("xx","yy")) match.arg(type)
outer <- function(type = c("zz","ww")) inner()
stopifnot(identical(outer(), "xx"))
g2 <- function(obj) UseMethod("g2")
g2.foo <- function(object, type = c("aa","bb")) match.arg(type)
stopifnot(identical(g2(structure(1, class="foo")), "aa"))
xy <- xy.coords(list(x=1:2, y=3:4))
stopifnot(identical(xy$x, c(1,2)), identical(xy$y, c(3,4)))
stopifnot(identical(strsplit("abc", NULL)[[1]], c("a","b","c")))
"#;
    session
        .eval_script(script)
        .expect("nlm/spline/matcharg regression");
}
/// GNU's encoding rules exactly — per-element CHARSXP marks immutable
/// once assigned, rawToChar answering unknown even over valid UTF-8,
/// bytes marks surviving c()/extraction/serialize roundtrips, distinct
/// invalid byte sequences never identical, overlong forms rejected,
/// and latin1 counting one character per byte.
#[test]
fn encoding_marks_durable_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
a <- 'é'
b <- rawToChar(charToRaw(a))
stopifnot(identical(Encoding(c(a, b)), c('UTF-8', 'unknown')))
stopifnot(identical(a, b))
d <- a
Encoding(d) <- 'bytes'
stopifnot(identical(Encoding(a), 'UTF-8'))
stopifnot(identical(Encoding(d), 'bytes'))
e <- c(d)
stopifnot(identical(Encoding(e), 'bytes'))
stopifnot(identical(Encoding(d[1]), 'bytes'))
stopifnot(identical(as.integer(charToRaw(d)), c(195L, 169L)))
x <- rawToChar(as.raw(c(0xff, 0xfe)))
y <- rawToChar(as.raw(c(0xff, 0xfd)))
stopifnot(!identical(x, y))
stopifnot(!validUTF8(x))
ov <- rawToChar(as.raw(c(0xc0, 0xaf)))
stopifnot(!validUTF8(ov))
stopifnot(validUTF8(NA_character_))
for (bad in c("\xf4\x91\x84\x91", "\xf8\x80\x80\x80\x81", "\xfc\x90\x80\x80\x80\x81",
              "\xc0\x80", "\xed\xa0\x80", "ok\xff"))
    stopifnot(is.na(utf8ToInt(bad)))
stopifnot(identical(utf8ToInt("\xf4\x8f\xbf\xbf"), 1114111L))
stopifnot(identical(utf8ToInt("oké"), c(111L, 107L, 233L)))
stopifnot(identical(intToUtf8(c(65L, 0L, 66L)), "AB"))
multi <- intToUtf8(c(65L, 0L, 233L, 0x10FFFF, NA_integer_, -1L, 0xD800L, 0x110000L), multiple=TRUE)
stopifnot(length(multi) == 8L, identical(multi[1:3], c("A", "", "é")),
          identical(utf8ToInt(multi[4]), 1114111L), all(is.na(multi[5:8])))
plane <- 0x10000:(0x10000 + 1023L)
shifted <- plane - 0x10000
pairs <- as.vector(rbind(0xD800 + shifted %/% 1024L, 0xDC00 + shifted %% 1024L))
encoded <- intToUtf8(pairs, allow_surrogate_pairs=TRUE)
stopifnot(identical(utf8ToInt(encoded), plane))
Encoding(x) <- 'bytes'
Encoding(y) <- 'latin1'
stopifnot(validEnc(x), validEnc(y))
stopifnot(nchar(y) == 2L)
stopifnot(nchar(d, type = 'bytes') == 2L)
err <- tryCatch(validUTF8(1), error = function(e) conditionMessage(e))
stopifnot(err == "invalid 'x' argument")
g <- 'abc'
Encoding(g) <- 'UTF-8'
stopifnot(identical(Encoding(g), 'unknown'))
s <- serialize(d, NULL)
d2 <- unserialize(s)
stopifnot(identical(Encoding(d2), 'bytes'))
stopifnot(identical(as.integer(charToRaw(d2)), c(195L, 169L)))
s3 <- serialize(a, NULL)
stopifnot(identical(Encoding(unserialize(s3)), 'UTF-8'))
s2 <- serialize(b, NULL)
stopifnot(identical(Encoding(unserialize(s2)), 'unknown'))
v <- validUTF8(c('a', 'é'))
stopifnot(identical(v, c(TRUE, TRUE)), is.null(names(v)))
m <- rawToChar(as.raw(c(0x61, 0xc3, 0xa9, 0x62)), multiple = TRUE)
stopifnot(identical(Encoding(m), c('unknown', 'unknown', 'unknown', 'unknown')))
"#;
    session
        .eval_script(script)
        .expect("encoding marks regression");
}

/// The GNU serialization stream contract exactly as the format
/// arranges — closures over the private entrypoints so argument
/// matching behaves normally, XDR/binary/ASCII round trips for the
/// version/xdr combinations, explicit diagnosis of refhook/invalid
/// targets, one frame per connection read, and in-memory raw writer
/// state feeding rawConnectionValue.
#[test]
fn rbg1_stream_contract_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
obj <- list(a = 1:3)
s <- serialize(connection = NULL, object = obj)
stopifnot(identical(s[1:2], charToRaw('X\n')))
stopifnot(identical(unserialize(s), obj))
# reversed named args dispatch through the closure normally
stopifnot(identical(serialize(connection = NULL, object = obj), s))
# partial tags match exactly as GNU's three-pass argument matching
stopifnot(identical(serialize(con = NULL, obj = obj, ver = 3L), s))
# version 2/3 ride as binary compatibility hints — both round trip
v2 <- serialize(obj, NULL, version = 2L)
v3 <- serialize(obj, NULL, version = 3L)
stopifnot(identical(unserialize(v2), obj), identical(unserialize(v3), obj))
# xdr hints accepted either way, still binary
stopifnot(identical(unserialize(serialize(obj, NULL, xdr = TRUE)), obj))
stopifnot(identical(unserialize(serialize(obj, NULL, xdr = FALSE)), obj))
# a side-effecting object increments exactly once
n <- 0
se <- function() { n <<- n + 1; 42L }
s42 <- serialize(se(), NULL)
stopifnot(n == 1, identical(unserialize(s42), 42L))
# ascii names a format exactly as GNU — the decimal stream round trips
sa <- serialize(obj, NULL, ascii = TRUE)
stopifnot(identical(sa[1:2], charToRaw('A\n')))
stopifnot(identical(unserialize(sa), obj))
# invalid options fail before writing anything to the connection
w <- rawConnection(raw(), 'wb')
err <- tryCatch(serialize(1L, w, version = 1L), error = function(e) conditionMessage(e))
stopifnot(err == 'version 1 not supported')
stopifnot(length(rawConnectionValue(w)) == 0)
# and before the object expression is forced — no misplaced side effects
n <- 0
err <- tryCatch(serialize(se(), NULL, version = 1L), error = function(e) conditionMessage(e))
stopifnot(n == 0)
# the validation messages exactly
err <- tryCatch(serialize(1), error = function(e) conditionMessage(e))
stopifnot(err == 'argument \"connection\" is missing, with no default')
err <- tryCatch(serialize(1, raw()), error = function(e) conditionMessage(e))
stopifnot(err == "'connection' must be a connection")
err <- tryCatch(serialize(obj, NULL, version = 1), error = function(e) conditionMessage(e))
stopifnot(err == 'version 1 not supported')
# GNU only invokes a hook when a persistent reference is encountered.
stopifnot(identical(serialize(obj, NULL, refhook = function(x) x), s))
stopifnot(identical(unserialize(s, refhook = 1), obj))
e <- new.env(parent = emptyenv())
wire <- serialize(list(e, e), NULL, refhook = function(value) "env-key")
restored <- new.env(parent = emptyenv())
pair <- unserialize(wire, refhook = function(key) {
    stopifnot(identical(key, "env-key"))
    restored
})
stopifnot(identical(pair[[1]], restored), identical(pair[[2]], restored))
# sequential frames through raw writer/reader connections
serialize(7L, w)
serialize(9L, w)
b <- rawConnectionValue(w)
close(w)
r <- rawConnection(b, 'rb')
stopifnot(identical(unserialize(r), 7L))
stopifnot(identical(unserialize(r), 9L))
stopifnot(inherits(try(unserialize(r), silent = TRUE), 'try-error'))
close(r)
# closed and write-only connections error explicitly
wr <- rawConnection(raw(), 'wb')
err <- tryCatch(unserialize(wr), error = function(e) conditionMessage(e))
stopifnot(err == 'cannot read from a write-mode connection')
close(wr)
rr <- rawConnection(serialize(1L, NULL), 'rb')
close(rr)
err <- tryCatch(unserialize(rr), error = function(e) conditionMessage(e))
stopifnot(err == 'invalid connection')
# EOF inside a truncated frame never partially advances — the malformed
# tail errors while the first frame already decoded intact
good <- serialize(42L, NULL)
r2 <- rawConnection(c(good, as.raw(c(88, 10, 0, 0, 1, 0, 0))), 'rb')
stopifnot(identical(unserialize(r2), 42L))
err <- tryCatch(unserialize(r2), error = function(e) conditionMessage(e))
stopifnot(err == 'malformed serialization stream')
# the malformed frame never advances the cursor — the same error repeats
err2 <- tryCatch(unserialize(r2), error = function(e) conditionMessage(e))
stopifnot(err2 == 'malformed serialization stream')
close(r2)
# raw writer semantics exactly as GNU: writes overwrite at the cursor
# extending only past the buffer end, appends start from the object's end
con <- rawConnection(as.raw(1:4), 'wb')
writeBin(as.raw(9), con)
stopifnot(identical(rawConnectionValue(con), as.raw(c(9, 2, 3, 4))))
close(con)
con <- rawConnection(as.raw(1:4), 'ab')
writeBin(as.raw(9), con)
stopifnot(identical(rawConnectionValue(con), as.raw(c(1, 2, 3, 4, 9))))
close(con)
con <- rawConnection(as.raw(1:4), 'wb')
writeBin(as.raw(rep(9, 6)), con)
stopifnot(identical(rawConnectionValue(con), as.raw(rep(9, 6))))
close(con)
# the open argument defaults to read, non-raw objects and bogus modes refuse
rd <- rawConnection(as.raw(1:4))
stopifnot(identical(readBin(rd, raw(1), 4), as.raw(1:4)))
close(rd)
stopifnot(inherits(try(rawConnection(NULL), silent = TRUE), 'try-error'))
stopifnot(inherits(try(rawConnection(1:3), silent = TRUE), 'try-error'))
stopifnot(inherits(try(rawConnection(raw(), 'bogus'), silent = TRUE), 'try-error'))
stopifnot(inherits(try(rawConnection(raw(), 'r+'), silent = TRUE), 'try-error'))
err <- tryCatch(rawConnectionValue(rd <- rawConnection(raw(2), 'rb')), error = function(e) conditionMessage(e))
stopifnot(err == "'con' is not an output rawConnection")
# caller-visible visibility: NULL prints for connections, raw prints for NULL
w3 <- rawConnection(raw(), 'wb')
stopifnot(withVisible(serialize(1L, w3))$visible)
close(w3)
stopifnot(withVisible(serialize(1L, NULL))$visible)
# the pre-existing native graph round trips independently of wire shape
x <- list(a = 1:3, b = c('x', NA), d = list(e = pi))
stopifnot(identical(unserialize(serialize(x, NULL)), x))
cx <- complex(3, 1, 2)
stopifnot(identical(unserialize(serialize(cx, NULL)), cx))
rx <- as.raw(c(0, 127, 255))
stopifnot(identical(unserialize(serialize(rx, NULL)), rx))
## saveRDS compression wrappers exactly as GNU — compress=TRUE the gzip
## default, FALSE the raw frame, the character codecs naming theirs, and
## every wrapper reading back transparently through the magic sniff.
tf <- tempfile()
x <- list(a = 1:3, b = c('x', NA), d = list(e = pi))
for (codec in list(TRUE, FALSE, 'gzip', 'bzip2', 'xz')) {
    saveRDS(x, tf, compress = codec)
    stopifnot(identical(readRDS(tf), x))
    unlink(tf)
}
## the uncompressed frame reads exactly as the raw stream shape — the
## compressed wrappers transparently inflate to the same frame bytes.
saveRDS(x, tf, compress = FALSE)
con <- file(tf, 'rb')
plain <- readBin(con, 'raw', 100000)
close(con)
stopifnot(identical(plain[1:2], charToRaw('X\n')))
stopifnot(identical(unserialize(plain), x))
saveRDS(x, tf, compress = TRUE)
con <- file(tf, 'rb')
compressed <- readBin(con, 'raw', 100000)
close(con)
## Binary file connections expose the exact compressed source bytes; an
## explicit gzcon wrapper performs the inflation exactly as GNU arranges.
stopifnot(!identical(compressed, plain))
stopifnot(identical(compressed[1:2], as.raw(c(0x1f, 0x8b))))
con <- gzcon(file(tf, 'rb'))
inflated <- readBin(con, 'raw', 100000)
close(con)
stopifnot(identical(inflated, plain))
stopifnot(identical(unserialize(inflated), x))
saveRDS(x, tf, compress = 'xz')
con <- file(tf, 'rb')
compressed_xz <- readBin(con, 'raw', 100000)
close(con)
stopifnot(!identical(compressed_xz, plain))
stopifnot(identical(compressed_xz[1:6], as.raw(c(0xfd, 0x37, 0x7a, 0x58, 0x5a, 0x00))))
unlink(tf)
## GNU's numeric switch quirk exactly — positions one through three name
## bzip2, xz and gzip exactly as the switch alternatives arrange.
tf <- tempfile()
for (position in 1:3) {
    saveRDS(x, tf, compress = position)
    stopifnot(identical(readRDS(tf), x))
    unlink(tf)
}
## invalid compress arguments error explicitly rather than writing
## uncompressed output silently — the messages exactly as GNU arranges.
err <- tryCatch(saveRDS(x, tf, compress = 'bogus'), error = function(e) conditionMessage(e))
stopifnot(err == "invalid 'compress' argument: bogus")
err <- tryCatch(saveRDS(x, tf, compress = NA), error = function(e) conditionMessage(e))
stopifnot(err == 'missing value where TRUE/FALSE needed')
err <- tryCatch(saveRDS(x, tf, compress = 5), error = function(e) conditionMessage(e))
stopifnot(err == "invalid 'compress' argument: 5")
err <- tryCatch(saveRDS(x, tf, compress = 'zstd'), error = function(e) conditionMessage(e))
stopifnot(err == 'zstd compression is not supported in this build')
## connection targets write the raw frame with compress ignored — the
## warning firing exactly when the argument is supplied.
w <- rawConnection(raw(), 'wb')
warned <- FALSE
withCallingHandlers(saveRDS(x, w, compress = TRUE),
    warning = function(w) { warned <<- TRUE; invokeRestart('muffleWarning') })
stopifnot(warned)
saveRDS(x, w)
close(w)
## Empty paths fail. ASCII and reference hooks round-trip through files.
err <- tryCatch(saveRDS(x, ''), error = function(e) conditionMessage(e))
stopifnot(err == "'file' must be a non-empty character string")
saveRDS(x, tf, ascii = TRUE, compress = FALSE)
stopifnot(identical(readRDS(tf), x))
con <- file(tf, 'rb')
ascii_bytes <- readBin(con, 'raw', 100000)
close(con)
stopifnot(identical(ascii_bytes[1:2], charToRaw('A\n')))
err <- tryCatch(saveRDS(x, tf, version = 1), error = function(e) conditionMessage(e))
stopifnot(err == 'version 1 not supported')
saveRDS(x, tf, refhook = function(value) value)
stopifnot(identical(readRDS(tf, refhook = 1), x))
saveRDS(e, tf, refhook = function(value) "saved-env")
stopifnot(identical(readRDS(tf, refhook = function(key) {
    stopifnot(identical(key, "saved-env"))
    restored
}), restored))
unlink(tf)
"#;
    session
        .eval_script(script)
        .expect("rbg1 stream contract regression");
    // The byte-level container contract exactly as GNU emits it —
    // gzip frames head with the 1f 8b magic, bzip2 with the
    // BZh-block magic, xz with the stream magic, the raw frame
    // passing through uncompressed, and every wrapper sniffing back
    // to the identical frame bytes.
    let frame = b"RBG1 frame payload bytes";
    let gzip = crate::primitives::compress_rds_bytes(
        &session.heap,
        frame,
        crate::primitives::RdsCompression::Gzip,
    )
    .expect("gzip wrap");
    assert_eq!(&gzip[..2], &[0x1f, 0x8b]);
    assert_eq!(
        crate::primitives::sniff_decompress(&gzip).as_deref(),
        Some(&frame[..])
    );
    let bzip = crate::primitives::compress_rds_bytes(
        &session.heap,
        frame,
        crate::primitives::RdsCompression::Bzip2,
    )
    .expect("bzip2 wrap");
    assert_eq!(&bzip[..4], b"BZh9");
    assert_eq!(
        crate::primitives::sniff_decompress(&bzip).as_deref(),
        Some(&frame[..])
    );
    let xz = crate::primitives::compress_rds_bytes(
        &session.heap,
        frame,
        crate::primitives::RdsCompression::Xz,
    )
    .expect("xz wrap");
    assert_eq!(&xz[..6], &[0xfd, b'7', b'z', b'X', b'Z', 0x00]);
    assert_eq!(
        crate::primitives::sniff_decompress(&xz).as_deref(),
        Some(&frame[..])
    );
    assert!(crate::primitives::sniff_decompress(frame).is_none());
}
