//! Session bootstrap: baked package provisioning, startup option seeding,
//! base/namespace wiring, internal wrappers, default package attachment, and
//! `.Options` synchronization.

use r_core::env;
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;

// Trusted startup sources need the same stack for installation and for
// independent namespace verification. Leave user evaluation limits intact.
pub(super) fn with_bootstrap_stack<T>(run: impl FnOnce() -> T) -> T {
    #[cfg(not(target_arch = "wasm32"))]
    {
        const STACK: usize = r_core::eval::DEFAULT_EVAL_STACK_BUDGET * 2;
        stacker::maybe_grow(STACK / 2, STACK, run)
    }
    #[cfg(target_arch = "wasm32")]
    run()
}

/// Materialize the byte resources of the baked installation into the
/// session filesystem. The store is write-through when browser mode is
/// disabled, so these entries are readable through exactly the paths
/// system.file reports without making the host temporary library pretend
/// to contain GNU's base packages.
fn provision_baked_package_files(heap: &mut Heap) {
    // The runtime's own resources share the browser-file store exactly as
    // reads hit those paths through vfile, but they are not host-imported
    // files — the provenance keys let the host file-management contract
    // enumerate only the embedder's own files while R-level directory
    // listing reconstructs the union.
    for &(package, description) in crate::assets::BAKED_PACKAGES {
        let key = format!(
            "{}/{package}/DESCRIPTION",
            crate::assets::BAKED_LIBRARY_ROOT
        );
        heap.io
            .browser_files
            .insert(key.clone(), description.as_bytes().to_vec());
        heap.io.runtime_resource_keys.insert(key);
    }
    // These installed directories are empty in the pinned build. They
    // cannot be reconstructed from the file keys as other directories are.
    for package in ["stats", "utils"] {
        let root = crate::assets::BAKED_LIBRARY_ROOT.trim_start_matches('/');
        heap.io
            .browser_directories
            .insert(format!("{root}/{package}/doc"));
    }
    for &(package, resource, bytes) in crate::assets::BAKED_PACKAGE_FILES {
        let key = format!("{}/{package}/{resource}", crate::assets::BAKED_LIBRARY_ROOT);
        heap.io.browser_files.insert(key.clone(), bytes.to_vec());
        heap.io.runtime_resource_keys.insert(key);
    }
    for &(resource, bytes) in crate::assets::R_HOME_FILES {
        let key = format!("{}/{resource}", crate::assets::R_HOME_ROOT);
        heap.io.browser_files.insert(key.clone(), bytes.to_vec());
        heap.io.runtime_resource_keys.insert(key);
    }
}

/// GNU's startup environment flags exactly: only the literal value "yes"
/// enables the package-source retention knobs. Browser sessions have no
/// process environment, so the wasm lane uses the unset default.
pub(super) fn startup_env_flag(name: &str) -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = name;
        false
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::env::var(name).is_ok_and(|value| value == "yes")
    }
}

/// GNU's environment structure: primitives live in a base environment
/// exactly as package:base; user code evaluates in a globalenv whose
/// enclosure chain reaches base — ls() sees only user bindings and
/// definitions never pollute the base frame.
pub fn bootstrap_env(heap: &mut Heap, interner: &mut SymbolInterner) -> ValueId {
    use crate::primitives::primitive_id_for_name;
    provision_baked_package_files(heap);
    let base = env::new_environment(heap, ValueId::EMPTY_ENV);
    for &name in crate::primitives::primitive_names() {
        let sym = interner.intern_symbol(name);
        let prim = primitive_id_for_name(name);
        assert!(prim.is_some(), "unmapped primitive: {name}");
        if let Some(prim) = prim {
            let object = heap.alloc(RObject::Primitive(prim));
            let res = env::define(heap, base, sym, object);
            assert!(res.is_ok(), "define primitive failed: {name}");
        }
    }
    // GNU's reserved typed-NA constants — bindings in base exactly as
    // GNU's base namespace carries them.
    let define_base = |heap: &mut Heap, interner: &mut SymbolInterner, name: &str, val: ValueId| {
        let sym = interner.intern_symbol(name);
        let res = env::define(heap, base, sym, val);
        assert!(res.is_ok(), "define base binding failed: {name}");
    };
    let na_int = heap.alloc(RObject::Integer(vec![r_core::object::NA_INTEGER]));
    define_base(heap, interner, "NA_integer_", na_int);
    let na_real = heap.alloc(RObject::Real(vec![f64::from_bits(
        r_core::object::NA_REAL_BITS,
    )]));
    define_base(heap, interner, "NA_real_", na_real);
    let pi_val = heap.alloc(RObject::Real(vec![std::f64::consts::PI]));
    define_base(heap, interner, "pi", pi_val);
    // letters and LETTERS — GNU's base constants exactly.
    let lower: Vec<_> = (b'a'..=b'z')
        .map(|c| interner.intern_string(&(c as char).to_string()))
        .collect();
    let letters_val = heap.alloc(RObject::String(lower));
    define_base(heap, interner, "letters", letters_val);
    let upper: Vec<_> = (b'A'..=b'Z')
        .map(|c| interner.intern_string(&(c as char).to_string()))
        .collect();
    let upper_val = heap.alloc(RObject::String(upper));
    define_base(heap, interner, "LETTERS", upper_val);
    let lib_str = interner.intern_string(crate::assets::BAKED_LIBRARY_ROOT);
    let lib_val = heap.alloc(RObject::String(vec![lib_str]));
    define_base(heap, interner, ".Library", lib_val);
    // GNU's startup options exactly as R's initialization seeds them —
    // the scalar defaults every session carries before the first
    // options() call, with .Options bound in base as their object form.
    if heap.eval.options.is_empty() {
        let keep_source_pkgs = startup_env_flag("R_KEEP_PKG_SOURCE") as i32;
        let keep_parse_data_pkgs = startup_env_flag("R_KEEP_PKG_PARSE_DATA") as i32;
        let mut seeded: Vec<(String, ValueId)> = Vec::new();
        for (key, value) in [
            ("width", RObject::Real(vec![80.0])),
            ("deparse.cutoff", RObject::Integer(vec![60])),
            ("digits", RObject::Integer(vec![7])),
            ("ts.eps", RObject::Real(vec![1e-5])),
            ("warn", RObject::Integer(vec![0])),
            ("warnPartialMatchArgs", RObject::Logical(vec![0])),
            ("warnPartialMatchDollar", RObject::Logical(vec![0])),
            ("warnPartialMatchAttr", RObject::Logical(vec![0])),
            ("scipen", RObject::Integer(vec![0])),
            ("timeout", RObject::Real(vec![60.0])),
            ("echo", RObject::Logical(vec![1])),
            ("verbose", RObject::Logical(vec![0])),
            ("expressions", RObject::Integer(vec![5000])),
            ("max.print", RObject::Integer(vec![99999])),
            ("warning.length", RObject::Integer(vec![1000])),
            ("nwarnings", RObject::Integer(vec![50])),
            ("keep.source", RObject::Logical(vec![0])),
            ("keep.source.pkgs", RObject::Logical(vec![keep_source_pkgs])),
            ("keep.parse.data", RObject::Logical(vec![1])),
            (
                "keep.parse.data.pkgs",
                RObject::Logical(vec![keep_parse_data_pkgs]),
            ),
            ("stringsAsFactors", RObject::Logical(vec![0])),
            ("useFancyQuotes", RObject::Logical(vec![1])),
            ("show.error.messages", RObject::Logical(vec![1])),
            ("catch.script.errors", RObject::Logical(vec![0])),
            ("showErrorCalls", RObject::Logical(vec![1])),
            ("showWarnCalls", RObject::Logical(vec![0])),
            ("check.bounds", RObject::Logical(vec![0])),
            ("show.coef.Pvalues", RObject::Logical(vec![1])),
            ("show.signif.stars", RObject::Logical(vec![1])),
            ("add.smooth", RObject::Logical(vec![1])),
        ] {
            let id = heap.alloc(value);
            seeded.push((key.to_string(), id));
        }
        for (key, text) in [
            ("prompt", "> "),
            ("continue", "+ "),
            ("na.action", "na.omit"),
            ("OutDec", "."),
            ("matprod", "default"),
            ("pkgType", "source"),
        ] {
            let id = heap.alloc(RObject::String(vec![interner.intern_string(text)]));
            seeded.push((key.to_string(), id));
        }
        heap.eval.options = seeded;
    }
    // .GlobalEnv resolves to the user environment itself — the global
    // exactly as GNU's top-level reference. GNU creates it through
    // R_NewHashedEnv(R_BaseEnv, 0), so its bindings enumerate in PJW
    // hash-bucket order rather than frame order.
    let user = env::new_hashed_environment(heap, base, 0);
    // The serialization codec recognizes both identities — closures
    // capture them by value and the wire carries them as pseudo-
    // references exactly as GNU's globalenv/baseenv items.
    heap.packages.global_env_id = Some(user);
    heap.packages.base_env_id = Some(base);
    sync_dot_options(heap, interner);
    define_base(heap, interner, ".GlobalEnv", user);
    // version and R.version share one list object — identical() over
    // them is TRUE exactly as GNU's aliased constants.
    {
        let info = crate::primitives::version_info(heap, interner);
        assert!(info.is_ok(), "named version list");
        if let Ok(info) = info {
            let class = heap.alloc(RObject::String(vec![interner.intern_string("simple.list")]));
            let version_list = r_core::prim::copy_with_attrib(heap, interner, info, "class", class);
            assert!(version_list.is_ok(), "classed version list");
            if let Ok(version_list) = version_list {
                define_base(heap, interner, "version", version_list);
                define_base(heap, interner, "R.version", version_list);
            }
        }
        let version_string = heap.alloc(RObject::String(vec![
            interner.intern_string(r_core::compatibility_target::VERSION_STRING),
        ]));
        define_base(heap, interner, "R.version.string", version_string);
    }
    let na_str = heap.alloc(RObject::String(vec![interner.intern_string("\0NA")]));
    define_base(heap, interner, "NA_character_", na_str);

    // GNU keeps two distinct base environments: package:base/baseenv() is
    // the terminal search-path exports environment, while the base namespace
    // is the lexical parent of every package imports frame. They bind the
    // same implementation objects but are not identical environments. Seed
    // the namespace with the primitive/constant frame assembled above; the
    // base R fragments then install primarily here and are copied into
    // baseenv after bootstrap's wrappers complete.
    let base_namespace = env::new_environment(heap, user);
    for sym in env::frame_symbols(heap, base) {
        if let Some(binding) = env::lookup_in_frame(heap, base, sym) {
            let _ = env::define(heap, base_namespace, sym, binding.value);
        }
    }
    heap.packages.base_namespace_id = Some(base_namespace);

    register_baked_packages(heap, interner, base);
    attach_default_packages(heap, interner, base, user);
    populate_rlevel_namespaces(heap, interner);
    install_internal_wrappers(heap, interner);
    // The public ls and objects aliases share a compiled GNU closure.
    // Decode directly because file.path and readRDS themselves depend on
    // bootstrap wrappers. The namespace must exist before decoding its env.
    let decoded_ls = r_core::gnuser::decode_rds(
        heap,
        interner,
        include_bytes!("../assets/packages/base/ls.rds"),
        base_namespace,
        &crate::primitives::primitive_id_for_name,
    );
    assert!(decoded_ls.is_some(), "pinned base ls closure must decode");
    if let Some((ls, _)) = decoded_ls {
        for name in ["ls", "objects"] {
            let res = env::define(heap, base_namespace, interner.intern_symbol(name), ls);
            assert!(
                res.is_ok(),
                "base namespace must admit the pinned ls closure"
            );
        }
    }
    // zzz.R's compatibility source spells the boot-time placeholder as
    // baseenv(); after the genuine namespace exists, both visible bindings
    // name the namespace object exactly as GNU's .BaseNamespaceEnv does.
    if let Some(base_namespace) = heap.packages.base_namespace_id {
        let sym = interner.intern_symbol(".BaseNamespaceEnv");
        let _ = env::define(heap, base_namespace, sym, base_namespace);
    }
    sync_base_namespace_to_baseenv(heap);
    crate::packages::refresh_package_imports(heap, interner);
    crate::packages::refresh_s3_method_tables(heap, interner, base);
    crate::packages::refresh_attached_package_environments(heap, interner, base);
    crate::packages::remove_rehomed_primitive_base_bindings(heap, interner, base);
    crate::packages::install_registered_native_symbols(heap, interner);

    // GNU starts with the default package namespaces loaded, but stats4 and
    // tools are dormant until loadNamespace/::/library asks for them. Their
    // predecoded object graphs remain identity-stable in namespace_runtime;
    // only the user-visible loaded registry is deferred.
    for package in ["stats4", "tools"] {
        heap.packages.package_registry.remove(package);
    }
    let canonical = [
        "compiler",
        "graphics",
        "utils",
        "grDevices",
        "stats",
        "datasets",
        "methods",
        "base",
    ];
    let mut order: Vec<String> = canonical
        .iter()
        .filter(|name| heap.packages.package_registry.contains_key(**name))
        .map(|name| (*name).to_string())
        .collect();
    for name in heap.packages.package_registry.keys() {
        if !order.iter().any(|known| known == name) {
            order.push(name.clone());
        }
    }
    order.retain(|name| heap.packages.package_registry.contains_key(name));
    heap.packages.loaded_namespace_order = order;
    crate::packages::seal_namespace_environments(heap, base);
    // Register only the original package closures. Dispatch still does a
    // fresh lookup, including the caller chain and registered S3 methods.
    for (pkg, name) in [
        ("base", "mean.default"),
        ("base", "[.factor"),
        ("utils", "type.convert.default"),
        ("utils", "head.default"),
        ("utils", "tail.default"),
    ] {
        let sym = interner.intern_symbol(name);
        if let Some(&ns) = heap.packages.package_registry.get(pkg)
            && let Some(binding) = env::lookup_in_frame(heap, ns, sym)
            && let Some(RObject::Closure { formals, body, env }) = heap.object(binding.value)
        {
            let key = [binding.value, *formals, *body, *env];
            heap.packages.default_methods.insert(sym, key);
        }
    }
    r_graphics::sync_device_bindings(heap, interner);
    user
}

/// Copy the base namespace's binding values into package:base. GNU keeps
/// independent binding cells in the two environments while the values are
/// the same implementation objects; copying values, not environments,
/// preserves exactly that observable identity behavior.
fn sync_base_namespace_to_baseenv(heap: &mut Heap) {
    let Some(base_namespace) = heap.packages.base_namespace_id else {
        return;
    };
    let Some(base) = heap.packages.base_env_id else {
        return;
    };
    for sym in env::frame_symbols(heap, base_namespace) {
        if let Some(binding) = env::lookup_in_frame(heap, base_namespace, sym) {
            let _ = env::define(heap, base, sym, binding.value);
        }
    }
}

/// GNU's .Internal-wrapped base functions are genuine closures in the base
/// namespace — rep_len is function(x, length.out) .Internal(rep_len(x,
/// length.out)) exactly as base/R/rep.R arranges, which is why formals,
/// body, and environment introspection all answer. The pure world installs
/// the same wrappers over its primitive dispatch: evaluation reaches the
/// primitive through .Internal's direct table resolution, so the wrapper
/// costs exactly one frame — matching GNU, where calling the closure is
/// the frame discipline too.
fn install_internal_wrappers(heap: &mut Heap, interner: &mut SymbolInterner) {
    use r_core::eval::eval;
    use r_core::parser::parse_native_expressions;
    const WRAPPERS: &str = concat!("rep_len <- function(x, length.out) .Internal(rep_len(x, length.out))
rep.int <- function(x, times) .Internal(rep.int(x, times))
identical <- function(x, y, num.eq = TRUE, single.NA = TRUE, attrib.as.set = TRUE, ignore.bytecode = TRUE, ignore.environment = FALSE, ignore.srcref = TRUE, extptr.as.ref = FALSE)
    .Internal(identical(x, y, num.eq, single.NA, attrib.as.set, ignore.bytecode, ignore.environment, ignore.srcref, extptr.as.ref))
file.path <- function(..., fsep = \"/\") .Internal(file.path(list(...), fsep))
loadNamespace <- function(package, lib.loc = NULL, keep.source = getOption(\"keep.source.pkgs\"), partial = FALSE, versionCheck = NULL)
    .Internal(rportLoadNamespace(package, lib.loc, versionCheck))
getNamespaceVersion <- function(ns) {
    ns <- asNamespace(ns)
    if (isBaseNamespace(ns)) c(version = as.character(getRversion()))
    else ns[[\".__NAMESPACE__.\"]][[\"spec\"]][\"version\"]
}
suppressPackageStartupMessages <- function(expr)
    withCallingHandlers(expr, packageStartupMessage = function(c) {
        r <- findRestart(\"muffleMessage\")
        if (!is.null(r)) invokeRestart(r)
    })
attachNamespace <- function(ns, pos = 2L, ...) {
    pkg <- if (is.character(ns)) ns[1L] else environmentName(ns)
    if (isNamespaceLoaded(\"methods\") && !identical(pkg, \"methods\")) {
        tryCatch(methods::cacheMetaData(asNamespace(pkg), TRUE), error = function(e) NULL)
    }
    res <- .Internal(rportAttachNamespace(ns, pos))
    invisible(res)
}
loadedNamespaces <- function() .Internal(rportLoadedNamespaces())
isNamespaceLoaded <- function(name) .Internal(rportIsNamespaceLoaded(name))
", include_str!("../assets/library.R"), "
identity <- function(x) x
dontCheck <- identity
cbind <- function(..., deparse.level = 1) .Internal(cbind(deparse.level, ...))
rbind <- function(..., deparse.level = 1) .Internal(rbind(deparse.level, ...))
summary <- function(object, ...) UseMethod(\"summary\")
plot <- function(x, y, ...) if (is.object(x)) UseMethod(\"plot\") else if (missing(y)) .Internal(plot(x, ...)) else .Internal(plot(x, y, ...))
print.AsIs <- function(x, ...) {
    cl <- oldClass(x)
    oldClass(x) <- cl[cl != \"AsIs\"]
    NextMethod(\"print\")
    invisible(x)
}
print.default <- function(x, digits = NULL, quote = TRUE, na.print = NULL, print.gap = NULL, right = FALSE, max = NULL, width = NULL, useSource = TRUE, ...) {
    missings <- c(missing(digits), missing(quote), missing(na.print), missing(print.gap), missing(right), missing(max), missing(width), missing(useSource))
    if (isS4(x) && .isMethodsDispatchOn() && all(missings) && length(list(...)) == 0L) {
        methods::show(x)
        return(invisible(x))
    }
    args <- pairlist(digits = digits, quote = quote, na.print = na.print, print.gap = print.gap, right = right, max = max, width = width, useSource = useSource, ...)
    .Internal(print.default(x, args, missings))
}
source <- function(file, local = FALSE, ..., keep.source = getOption(\"keep.source\")) {
    envir <- if (isTRUE(local)) parent.frame() else local
    if (!missing(file) && inherits(file, \"connection\")) {
        lines <- readLines(file, warn = FALSE)
        sf <- if (isTRUE(keep.source)) srcfilecopy(summary(file)$description, lines) else NULL
        parsed <- parse(text = lines, keep.source = isTRUE(keep.source), srcfile = sf)
        target <- if (is.environment(envir)) envir else .GlobalEnv
        res <- list(value = NULL, visible = FALSE)
        for (i in seq_along(parsed)) {
            res <- withVisible(eval(parsed[[i]], envir = target))
        }
        return(invisible(res))
    }
    if (missing(file)) {
        .Internal(source(local = envir, ..., keep.source = keep.source))
    } else {
        .Internal(source(file = file, local = envir, ..., keep.source = keep.source))
    }
}
environmentIsLocked <- function(env) .Internal(environmentIsLocked(env))
lockEnvironment <- function(env, bindings = FALSE) .Internal(lockEnvironment(env, bindings))
lockBinding <- function(sym, env) .Internal(lockBinding(sym, env))
unlockBinding <- function(sym, env) .Internal(unlockBinding(sym, env))
bindingIsLocked <- function(sym, env) .Internal(bindingIsLocked(sym, env))
makeActiveBinding <- function(sym, fun, env) .Internal(makeActiveBinding(sym, fun, env))
bindingIsActive <- function(sym, env) .Internal(bindingIsActive(sym, env))
activeBindingFunction <- function(sym, env) {
    if (is.character(sym)) sym <- as.name(sym)
    .Internal(activeBindingFunction(sym, env))
}
reg.finalizer <- function(e, f, onexit = FALSE) .Internal(reg.finalizer(e, f, onexit))
Sys.info <- function() .Internal(Sys.info())
body <- function(fun = sys.function(sys.parent())) {
    if (is.character(fun))
        fun <- get(fun, mode = \"function\", envir = parent.frame())
    .Internal(body(fun))
}
as.data.frame <- function(x, row.names = NULL, optional = FALSE, ...) {
    if (is.null(x))
        return(as.data.frame(list()))
    UseMethod(\"as.data.frame\")
}
");
    let Some(base) = heap
        .packages
        .base_namespace_id
        .or(heap.packages.base_env_id)
    else {
        return;
    };
    let Ok(expressions) = parse_native_expressions(WRAPPERS, heap, interner) else {
        return;
    };
    for expr in &expressions {
        let _ = eval(heap, interner, *expr, base);
    }
    if let Some(utils) = find_namespace_frame(heap, interner, "utils")
        && let Ok(expressions) = parse_native_expressions(
            "packageVersion <- function(pkg, lib.loc = NULL) package_version(.Internal(rportPackageVersion(pkg, lib.loc)))",
            heap,
            interner,
        )
    {
        for expression in expressions {
            let _ = eval(heap, interner, expression, utils);
        }
    }
    // GNU's pbeta is a stats-namespace closure exactly as the package
    // export arranges — the wrapper activation carrying the user's call
    // so warnings signaled inside attribute to it verbatim. The stats
    // attachment shadows base in the search chain exactly as GNU, so the
    // wrapper installs where resolution lands.
    const STATS_WRAPPERS: &str = "pbeta <- function(q, shape1, shape2, ncp = 0, lower.tail = TRUE, log.p = FALSE) {
    if (missing(ncp))
        .Internal(pbeta(q, shape1, shape2, lower.tail = lower.tail, log.p = log.p))
    else
        .Internal(pbeta(q, shape1, shape2, ncp = ncp, lower.tail = lower.tail, log.p = log.p))
}
pbinom <- function(q, size, prob, lower.tail = TRUE, log.p = FALSE) .Call(C_pbinom, q, size, prob, lower.tail, log.p)
";
    if let Some(stats) = find_namespace_frame(heap, interner, "stats")
        && let Ok(exprs) = parse_native_expressions(STATS_WRAPPERS, heap, interner)
    {
        for expr in &exprs {
            let _ = eval(heap, interner, *expr, stats);
        }
        if let Some(attached) = heap
            .packages
            .namespace_runtime
            .get("stats")
            .and_then(|rt| rt.attached_env)
        {
            for name in ["pbeta", "pbinom"] {
                let sym = interner.intern_symbol(name);
                if let Some(binding) = env::lookup_in_frame(heap, stats, sym) {
                    let _ = env::define(heap, attached, sym, binding.value);
                }
            }
        }
    }
}

/// Resolve a registered package's namespace frame exactly as the
/// namespace registry arranges — absent packages answer nothing.
fn find_namespace_frame(
    heap: &mut Heap,
    _interner: &mut SymbolInterner,
    name: &str,
) -> Option<ValueId> {
    heap.packages.package_registry.get(name).copied()
}

/// GNU populates package namespaces with R-level closures defined in the
/// package's own sources — modifyList, most of stats modeling, the print
/// methods. The pure world evaluates the pinned per-package R sources into
/// their namespace environments exactly as GNU's lazy-load installation
/// does: each definition binds in the namespace and closures capture it as
/// their enclosure, so namespace-internal references resolve namespace-first
/// exactly as GNU. Evaluation is best-effort at bootstrap — a definition
/// whose primitives are unimplemented stays absent, mirroring the
/// unimplemented-export surface exactly as the primitive remainder does.
fn populate_rlevel_namespaces(heap: &mut Heap, interner: &mut SymbolInterner) {
    use r_core::eval::eval;
    use r_core::parser::parse_native_expressions;
    // Base functions install into the base environment itself exactly as
    // GNU's base R sources do; package functions install into their
    // namespace environments.
    for (package, source) in crate::assets::namespace_sources() {
        let target = if package == "base" {
            heap.packages
                .base_namespace_id
                .or(heap.packages.base_env_id)
        } else {
            // Packages outside the baked-export set — compiler carries no
            // baked manifest — still install their namespace exactly as
            // GNU's load registration does: fresh frame enclosing base,
            // registered under the package name so :: resolution finds it.
            match heap.packages.package_registry.get(package).copied() {
                some @ Some(_) => some,
                None => {
                    let Some(base) = heap.packages.base_env_id else {
                        continue;
                    };
                    let namespace = r_core::env::new_environment(heap, base);
                    heap.register_loaded_namespace(package, namespace);
                    Some(namespace)
                }
            }
        };
        let Some(namespace) = target else {
            continue;
        };
        if package == "stats" {
            let roots = heap.eval.eval_roots.frame();
            let loader = roots
                .protect(heap.alloc(RObject::Primitive(crate::primitives::LAZY_PACKAGE_VARIABLE)));
            let pkg_str =
                roots.protect(heap.alloc(RObject::String(vec![interner.intern_string("stats")])));
            for &(name, _, _) in crate::assets::STATS_LAZY_BINDINGS {
                let sym = interner.intern_symbol(name);
                let promise = crate::packages::make_lazy_variable_promise_shared(
                    heap, interner, loader, pkg_str, name, namespace,
                );
                let _ = env::define(heap, namespace, sym, promise);
            }
        }
        let Ok(expressions) = parse_native_expressions(source.as_ref(), heap, interner) else {
            continue;
        };
        for expr in &expressions {
            let _ = eval(heap, interner, *expr, namespace);
        }
        if package == "compiler" {
            // src/library/compiler/NAMESPACE. Private opcode tables and
            // compiler state stay in the closure environment, never on
            // the attached search path or the public :: surface.
            let exports = env::new_environment(heap, ValueId::EMPTY_ENV);
            for name in [
                "cmpfun",
                "cmpfile",
                "loadcmp",
                "compile",
                "disassemble",
                "enableJIT",
                "compilePKGS",
                "getCompilerOption",
                "setCompilerOptions",
            ] {
                let sym = interner.intern_symbol(name);
                if env::lookup_in_frame(heap, namespace, sym).is_some() {
                    let target = heap.alloc(RObject::String(vec![interner.intern_string(name)]));
                    let res = env::define(heap, exports, sym, target);
                    assert!(res.is_ok(), "fresh compiler export");
                }
            }
            let s3_sym = interner.intern_symbol(".__S3MethodsTable__.");
            let s3_table = env::new_environment(heap, ValueId::EMPTY_ENV);
            let _ = env::define(heap, namespace, s3_sym, s3_table);
            let pkg_sym = interner.intern_symbol(".packageName");
            let pkg_val = heap.alloc(RObject::String(vec![interner.intern_string("compiler")]));
            let _ = env::define(heap, namespace, pkg_sym, pkg_val);
            let runtime = heap
                .packages
                .namespace_runtime
                .entry(package.to_owned())
                .or_default();
            runtime.namespace_env = Some(namespace);
            runtime.exports_env = Some(exports);
            runtime.s3methods_env = Some(s3_table);
        }
    }
}

/// The pinned baked-package export manifests, decoded and resolved at
/// bootstrap: every package namespace binds the exports the pinned
/// metadata declares, resolved against the base environment's bindings
/// exactly as GNU's namespace population links package code — the pure
/// world carries the implementations as base primitives, so population
/// is a name-linking pass with no code loading. Names without a base
/// binding belong to the unimplemented remainder and stay absent until
/// the primitive lands, exactly mirroring GNU's undefined-export error
/// surface at use time rather than at attach time.
fn register_baked_packages(heap: &mut Heap, interner: &mut SymbolInterner, base: ValueId) {
    // Baked packages with conversion lazy databases install their real
    // namespace object graph here. The lazy promises are deliberately in
    // place before the legacy R-level fragment pass below: those fragments
    // still overwrite the same names exactly as the current flat bootstrap
    // arrangement requires, while every otherwise missing GNU binding now
    // has its database-backed definition.
    let lexical_base = heap.packages.base_namespace_id.unwrap_or(base);
    crate::packages::initialize_baked_package_namespaces(heap, interner, lexical_base);
    crate::packages::link_primitive_namespace_bindings(heap, interner, base);
    // The registry names the base namespace, not package:base. GNU's
    // asNamespace("base") is deliberately distinct from baseenv(); the two
    // environments share implementation objects but have different lexical
    // parents and search-path roles.
    heap.register_loaded_namespace("base", lexical_base);
    let datasets = env::new_environment(heap, lexical_base);
    let attached = env::new_environment(heap, base);
    let info = env::new_environment(heap, ValueId::EMPTY_ENV);
    let name = heap.alloc(RObject::String(vec![interner.intern_string("datasets")]));
    let path = crate::packages::builtin_package_path(heap, interner, "datasets");
    let _ = env::define(heap, info, interner.intern_symbol("spec"), name);
    let _ = env::define(heap, info, interner.intern_symbol("path"), path);
    let _ = env::define(
        heap,
        datasets,
        interner.intern_symbol(".__NAMESPACE__."),
        info,
    );
    crate::packages::name_package_attachment(heap, interner, attached, datasets, "datasets");
    // GNU's lazydata arrangement exactly — every pinned dataset lives in
    // the namespace's lazydata metadata environment (accessible via :: and
    // via package:datasets attachment), NOT directly in the datasets
    // namespace frame (so datasets:::swiss errors as GNU requires).
    let lazydata = env::new_environment(heap, ValueId::EMPTY_ENV);
    let _ = env::define(heap, info, interner.intern_symbol("lazydata"), lazydata);
    let s3_table = env::new_environment(heap, ValueId::EMPTY_ENV);
    let _ = env::define(
        heap,
        datasets,
        interner.intern_symbol(".__S3MethodsTable__."),
        s3_table,
    );
    let _ = env::define(heap, datasets, interner.intern_symbol(".packageName"), name);
    for (object, _, _) in crate::datasets::OBJECTS {
        let promise = crate::packages::make_lazy_variable_promise(
            heap, interner, "datasets", object, datasets,
        );
        let sym = interner.intern_symbol(object);
        let _ = env::define(heap, lazydata, sym, promise);
        let _ = env::define(heap, attached, sym, promise);
    }
    heap.register_loaded_namespace("datasets", datasets);
    let runtime = heap
        .packages
        .namespace_runtime
        .entry("datasets".into())
        .or_default();
    runtime.namespace_env = Some(datasets);
    runtime.attached_env = Some(attached);
    runtime.lazydata_env = Some(lazydata);
}

/// Attach the printed name exactly as GNU's environment naming — the
/// attribute chain search() reads when reporting the path.
fn name_environment(heap: &mut Heap, interner: &mut SymbolInterner, target: ValueId, label: &str) {
    let name_sym = interner.intern_symbol("name");
    let name_val = heap.alloc(RObject::String(vec![interner.intern_string(label)]));
    let tag_obj = heap.alloc(RObject::Symbol {
        name: name_sym,
        value: ValueId::UNBOUND,
        internal: ValueId::NIL,
    });
    let chain = heap.alloc(RObject::Pairlist {
        car: name_val,
        cdr: ValueId::NIL,
        tag: tag_obj,
    });
    if let Some(slot) = heap.get_mut(target) {
        slot.attrib = chain;
    }
}

/// GNU's default search path exactly as Rscript assembles it: the six
/// standard packages pre-attached between .GlobalEnv and base, with the
/// Autoloads environment ahead of base. Namespaces chain through their
/// enclosure slots in attachment order — the pure world's namespaces are
/// the attached environments directly, since implementations live in
/// base and attachment is a name-resolution shell either way.
fn attach_default_packages(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    base: ValueId,
    user: ValueId,
) {
    let order = [
        "stats",
        "graphics",
        "grDevices",
        "utils",
        "datasets",
        "methods",
    ];
    let autoloads = env::new_environment(heap, base);
    name_environment(heap, interner, autoloads, "Autoloads");
    // GNU binds `.AutoloadEnv` in base to the exact "Autoloads" environment
    // attached ahead of base on the search path.
    let autoload_sym = interner.intern_symbol(".AutoloadEnv");
    let _ = env::define(heap, base, autoload_sym, autoloads);
    // Link base-ward: each package's enclosure is the next environment
    // down the chain exactly as GNU's attach ordering arranges.
    let mut chain_envs: Vec<ValueId> = Vec::new();
    for package in order {
        let attached = heap
            .packages
            .namespace_runtime
            .get(package)
            .and_then(|runtime| runtime.attached_env)
            .or_else(|| heap.packages.package_registry.get(package).copied());
        if let Some(ns) = attached {
            chain_envs.push(ns);
        }
    }
    chain_envs.push(autoloads);
    chain_envs.push(base);
    // user -> stats -> graphics -> ... -> methods -> Autoloads -> base
    let mut head = user;
    for window in chain_envs.windows(2) {
        let (env, next) = (window[0], window[1]);
        if let Some(RObject::Environment { enclos, .. }) = heap.object_mut(env) {
            *enclos = next;
        }
        let _ = head;
        head = env;
    }
    if let Some(first) = chain_envs.first()
        && let Some(RObject::Environment { enclos, .. }) = heap.object_mut(user)
    {
        *enclos = *first;
    }
}

/// `.Options` — GNU's object form of the live options store, rebound in
/// baseenv after every mutation exactly as do_options arranges.
pub fn sync_dot_options(heap: &mut Heap, interner: &mut SymbolInterner) {
    let items: Vec<ValueId> = heap.eval.options.iter().map(|(_, v)| *v).collect();
    let names: Vec<r_core::intern::InternedStr> = heap
        .eval
        .options
        .iter()
        .map(|(n, _)| interner.intern_string(n))
        .collect();
    let result = heap.alloc(RObject::List(items));
    let names_vec = heap.alloc(RObject::String(names));
    let named = r_core::prim::copy_with_attrib(heap, interner, result, "names", names_vec)
        .unwrap_or(result);
    if let Some(base) = heap.packages.base_env_id {
        let sym = interner.intern_symbol(".Options");
        let _ = env::define_unlocked_internal(heap, base, sym, named);
    }
    if let Some(base_namespace) = heap.packages.base_namespace_id {
        let sym = interner.intern_symbol(".Options");
        let _ = env::define_unlocked_internal(heap, base_namespace, sym, named);
    }
}
