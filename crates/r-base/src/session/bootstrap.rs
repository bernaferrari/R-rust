//! Session bootstrap: baked package provisioning, startup option seeding,
//! base/namespace wiring, internal wrappers, default package attachment, and
//! `.Options` synchronization.

use r_core::env;
use r_core::eval::EvalError;
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;

/// An installation error owns its diagnostics so a failed session can
/// discard its heap before the host reports the failure.
#[derive(Debug)]
pub enum BootstrapError {
    Setup(String),
    Parse {
        package: &'static str,
        source: &'static str,
        message: String,
    },
    Evaluation {
        package: &'static str,
        source: &'static str,
        expression: usize,
        message: String,
    },
}

impl std::fmt::Display for BootstrapError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Setup(message) => f.write_str(message),
            Self::Parse {
                package,
                source,
                message,
            } => {
                write!(f, "parsing {package} {source}: {message}")
            }
            Self::Evaluation {
                package,
                source,
                expression,
                message,
            } => {
                write!(
                    f,
                    "evaluating {package} {source}, expression {expression}: {message}"
                )
            }
        }
    }
}

impl std::error::Error for BootstrapError {}

fn install_source(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    namespace: ValueId,
    package: &'static str,
    source: &'static str,
    text: &str,
) -> Result<(), BootstrapError> {
    let expressions =
        r_core::parser::parse_native_expressions(text, heap, interner).map_err(|error| {
            BootstrapError::Parse {
                package,
                source,
                message: error.to_string(),
            }
        })?;
    let roots = heap.eval.eval_roots.frame();
    for &expr in &expressions {
        roots.protect(expr);
    }
    for (index, expr) in expressions.into_iter().enumerate() {
        r_core::eval::eval(heap, interner, expr, namespace).map_err(|signal| {
            BootstrapError::Evaluation {
                package,
                source,
                expression: index + 1,
                message: super::render_eval_error(&signal),
            }
        })?;
    }
    Ok(())
}

pub(crate) fn define(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    target: ValueId,
    package: &str,
    name: &str,
    value: ValueId,
) -> Result<(), BootstrapError> {
    env::define(heap, target, interner.intern_symbol(name), value).map_err(|error| {
        BootstrapError::Setup(format!(
            "defining {package}::{name}: {}",
            error.message(name)
        ))
    })
}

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

/// Initialize a fresh runtime. Discard the heap on failure because earlier
/// expressions may already have installed bindings.
pub fn try_bootstrap_env(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
) -> Result<ValueId, BootstrapError> {
    // Direct callers may provide an empty runtime or their own dispatch hooks.
    if heap.eval.primitive_dispatcher.is_none() {
        r_core::eval::jit::install_base_dispatch(heap, crate::primitives::call_primitive);
    }
    heap.eval
        .warning_dispatcher
        .get_or_insert(crate::primitives::signal_warning_with_call);
    heap.eval
        .primitive_lookup
        .get_or_insert(crate::primitives::primitive_id_for_name);
    with_bootstrap_stack(|| initialize(heap, interner))
}

fn initialize(heap: &mut Heap, interner: &mut SymbolInterner) -> Result<ValueId, BootstrapError> {
    provision_baked_package_files(heap);
    let base = env::new_environment(heap, ValueId::EMPTY_ENV);
    let define_base = |heap: &mut Heap, interner: &mut SymbolInterner, name: &str, val: ValueId| {
        define(heap, interner, base, "base", name, val)
    };
    for &name in crate::primitives::primitive_names() {
        let primitive = crate::primitives::primitive_id_for_name(name)
            .ok_or_else(|| BootstrapError::Setup(format!("unmapped primitive: {name}")))?;
        let object = heap.alloc(RObject::Primitive(primitive));
        define_base(heap, interner, name, object)?;
    }
    let na_int = heap.alloc(RObject::Integer(vec![r_core::object::NA_INTEGER]));
    define_base(heap, interner, "NA_integer_", na_int)?;
    let na_real = heap.alloc(RObject::Real(vec![f64::from_bits(
        r_core::object::NA_REAL_BITS,
    )]));
    define_base(heap, interner, "NA_real_", na_real)?;
    let pi_val = heap.alloc(RObject::Real(vec![std::f64::consts::PI]));
    define_base(heap, interner, "pi", pi_val)?;
    // letters and LETTERS — GNU's base constants exactly.
    let lower: Vec<_> = (b'a'..=b'z')
        .map(|c| interner.intern_string(&(c as char).to_string()))
        .collect();
    let letters_val = heap.alloc(RObject::String(lower));
    define_base(heap, interner, "letters", letters_val)?;
    let upper: Vec<_> = (b'A'..=b'Z')
        .map(|c| interner.intern_string(&(c as char).to_string()))
        .collect();
    let upper_val = heap.alloc(RObject::String(upper));
    define_base(heap, interner, "LETTERS", upper_val)?;
    let lib_str = interner.intern_string(crate::assets::BAKED_LIBRARY_ROOT);
    let lib_val = heap.alloc(RObject::String(vec![lib_str]));
    define_base(heap, interner, ".Library", lib_val)?;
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
    define_base(heap, interner, ".GlobalEnv", user)?;
    // version and R.version share one list object — identical() over
    // them is TRUE exactly as GNU's aliased constants.
    {
        let info = crate::primitives::version_info(heap, interner).map_err(|error| {
            BootstrapError::Setup(format!(
                "building R.version: {}",
                super::render_eval_error(&error)
            ))
        })?;
        let class = heap.alloc(RObject::String(vec![interner.intern_string("simple.list")]));
        let version_list = r_core::prim::copy_with_attrib(heap, interner, info, "class", class)
            .map_err(|error| BootstrapError::Setup(format!("classing R.version: {error}")))?;
        define_base(heap, interner, "version", version_list)?;
        define_base(heap, interner, "R.version", version_list)?;
        let version_string = heap.alloc(RObject::String(vec![
            interner.intern_string(r_core::compatibility_target::VERSION_STRING),
        ]));
        define_base(heap, interner, "R.version.string", version_string)?;
    }
    let na_str = heap.alloc(RObject::String(vec![interner.intern_string("\0NA")]));
    define_base(heap, interner, "NA_character_", na_str)?;

    // GNU keeps two distinct base environments: package:base/baseenv() is
    // the terminal search-path exports environment, while the base namespace
    // is the lexical parent of every package imports frame. They bind the
    // same implementation objects but are not identical environments. Seed
    // the namespace with the primitive/constant frame assembled above; the
    // base R fragments then install primarily here and are copied into
    // baseenv after bootstrap's wrappers complete.
    let base_namespace = env::new_environment(heap, user);
    copy_bindings(heap, interner, base, base_namespace)?;
    heap.packages.base_namespace_id = Some(base_namespace);
    sync_dot_options(heap, interner).map_err(|error| BootstrapError::Setup(error.to_string()))?;

    register_baked_packages(heap, interner, base, base_namespace)?;
    attach_default_packages(heap, interner, base, user)?;
    populate_rlevel_namespaces(heap, interner, base, base_namespace)?;
    install_internal_wrappers(heap, interner, base_namespace)?;
    // The public ls and objects aliases share a compiled GNU closure.
    // Decode directly because file.path and readRDS themselves depend on
    // bootstrap wrappers. The namespace must exist before decoding its env.
    let (ls, _) = r_core::gnuser::decode_rds(
        heap,
        interner,
        include_bytes!("../assets/packages/base/ls.rds"),
        base_namespace,
        &crate::primitives::primitive_id_for_name,
    )
    .ok_or_else(|| BootstrapError::Setup("decoding base/ls.rds failed".into()))?;
    for name in ["ls", "objects"] {
        define(heap, interner, base_namespace, "base", name, ls)?;
    }
    define(
        heap,
        interner,
        base_namespace,
        "base",
        ".BaseNamespaceEnv",
        base_namespace,
    )?;
    copy_bindings(heap, interner, base_namespace, base)?;
    crate::packages::refresh_package_imports(heap, interner);
    crate::packages::refresh_s3_method_tables(heap, interner, base)?;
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
    Ok(user)
}

/// The base namespace and package:base keep independent binding cells
/// pointing to the same values. Bootstrap copies them in both directions.
fn copy_bindings(
    heap: &mut Heap,
    interner: &SymbolInterner,
    source: ValueId,
    target: ValueId,
) -> Result<(), BootstrapError> {
    for sym in env::frame_symbols(heap, source) {
        let name = interner.symbol_name(sym);
        let binding = env::lookup_in_frame(heap, source, sym)
            .ok_or_else(|| BootstrapError::Setup(format!("missing base binding {name}")))?;
        env::define(heap, target, sym, binding.value).map_err(|error| {
            BootstrapError::Setup(format!("copying base::{name}: {}", error.message(name)))
        })?;
    }
    Ok(())
}

/// GNU's .Internal-wrapped base functions are genuine closures in the base
/// namespace — rep_len is function(x, length.out) .Internal(rep_len(x,
/// length.out)) exactly as base/R/rep.R arranges, which is why formals,
/// body, and environment introspection all answer. The pure world installs
/// the same wrappers over its primitive dispatch: evaluation reaches the
/// primitive through .Internal's direct table resolution, so the wrapper
/// costs exactly one frame — matching GNU, where calling the closure is
/// the frame discipline too.
fn install_internal_wrappers(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    base: ValueId,
) -> Result<(), BootstrapError> {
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
    install_source(heap, interner, base, "base", "wrappers", WRAPPERS)?;
    install_package_wrappers(heap, interner)
}

/// Optional namespaces may be absent, but each registered package must
/// receive its complete wrapper set.
fn install_package_wrappers(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
) -> Result<(), BootstrapError> {
    if let Some(&utils) = heap.packages.package_registry.get("utils") {
        install_source(
            heap,
            interner,
            utils,
            "utils",
            "wrappers",
            "packageVersion <- function(pkg, lib.loc = NULL) package_version(.Internal(rportPackageVersion(pkg, lib.loc)))",
        )?;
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
    if let Some(&stats) = heap.packages.package_registry.get("stats") {
        install_source(heap, interner, stats, "stats", "wrappers", STATS_WRAPPERS)?;
        if let Some(attached) = heap
            .packages
            .namespace_runtime
            .get("stats")
            .and_then(|rt| rt.attached_env)
        {
            for name in ["pbeta", "pbinom"] {
                let sym = interner.intern_symbol(name);
                let binding = env::lookup_in_frame(heap, stats, sym).ok_or_else(|| {
                    BootstrapError::Setup(format!("missing stats wrapper {name}"))
                })?;
                define(heap, interner, attached, "stats", name, binding.value)?;
            }
        }
    }
    Ok(())
}

/// Every bundled fragment must install successfully. A package without
/// an export manifest (e.g. compiler) gets a fresh namespace.
fn populate_rlevel_namespaces(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    base: ValueId,
    base_namespace: ValueId,
) -> Result<(), BootstrapError> {
    for (package, source) in crate::assets::namespace_sources() {
        let namespace = if package == "base" {
            base_namespace
        } else if let Some(&namespace) = heap.packages.package_registry.get(package) {
            namespace
        } else {
            let namespace = env::new_environment(heap, base);
            heap.register_loaded_namespace(package, namespace);
            namespace
        };
        if package == "stats" {
            let roots = heap.eval.eval_roots.frame();
            let loader = roots
                .protect(heap.alloc(RObject::Primitive(crate::primitives::LAZY_PACKAGE_VARIABLE)));
            let pkg_str =
                roots.protect(heap.alloc(RObject::String(vec![interner.intern_string("stats")])));
            for &(name, _, _) in crate::assets::STATS_LAZY_BINDINGS {
                let promise = crate::packages::make_lazy_variable_promise_shared(
                    heap, interner, loader, pkg_str, name, namespace,
                );
                define(heap, interner, namespace, package, name, promise)?;
            }
        }
        install_source(
            heap,
            interner,
            namespace,
            package,
            "namespace",
            source.as_ref(),
        )?;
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
                    define(heap, interner, exports, package, name, target)?;
                }
            }
            let s3_table = env::new_environment(heap, ValueId::EMPTY_ENV);
            define(
                heap,
                interner,
                namespace,
                package,
                ".__S3MethodsTable__.",
                s3_table,
            )?;
            let pkg_val = heap.alloc(RObject::String(vec![interner.intern_string("compiler")]));
            define(heap, interner, namespace, package, ".packageName", pkg_val)?;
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
    Ok(())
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
fn register_baked_packages(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    base: ValueId,
    lexical_base: ValueId,
) -> Result<(), BootstrapError> {
    // Baked packages with conversion lazy databases install their real
    // namespace object graph here. The lazy promises are deliberately in
    // place before the legacy R-level fragment pass below: those fragments
    // still overwrite the same names exactly as the current flat bootstrap
    // arrangement requires, while every otherwise missing GNU binding now
    // has its database-backed definition.
    crate::packages::initialize_baked_package_namespaces(heap, interner, lexical_base)?;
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
    define(heap, interner, info, "datasets", "spec", name)?;
    define(heap, interner, info, "datasets", "path", path)?;
    define(
        heap,
        interner,
        datasets,
        "datasets",
        ".__NAMESPACE__.",
        info,
    )?;
    crate::packages::name_package_attachment(heap, interner, attached, datasets, "datasets");
    // GNU's lazydata arrangement exactly — every pinned dataset lives in
    // the namespace's lazydata metadata environment (accessible via :: and
    // via package:datasets attachment), NOT directly in the datasets
    // namespace frame (so datasets:::swiss errors as GNU requires).
    let lazydata = env::new_environment(heap, ValueId::EMPTY_ENV);
    define(heap, interner, info, "datasets", "lazydata", lazydata)?;
    let s3_table = env::new_environment(heap, ValueId::EMPTY_ENV);
    define(
        heap,
        interner,
        datasets,
        "datasets",
        ".__S3MethodsTable__.",
        s3_table,
    )?;
    define(heap, interner, datasets, "datasets", ".packageName", name)?;
    for (object, _, _) in crate::datasets::OBJECTS {
        let promise = crate::packages::make_lazy_variable_promise(
            heap, interner, "datasets", object, datasets,
        );
        define(heap, interner, lazydata, "datasets", object, promise)?;
        define(heap, interner, attached, "datasets", object, promise)?;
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
    Ok(())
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
) -> Result<(), BootstrapError> {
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
    define(heap, interner, base, "base", ".AutoloadEnv", autoloads)?;
    // Link base-ward: each package's enclosure is the next environment
    // down the chain exactly as GNU's attach ordering arranges.
    let mut chain_envs: Vec<ValueId> = Vec::new();
    for package in order {
        let attached = heap
            .packages
            .namespace_runtime
            .get(package)
            .and_then(|runtime| runtime.attached_env)
            .ok_or_else(|| {
                BootstrapError::Setup(format!("missing attachment for default package {package}"))
            })?;
        chain_envs.push(attached);
    }
    chain_envs.push(autoloads);
    chain_envs.push(base);
    // user -> stats -> graphics -> ... -> methods -> Autoloads -> base
    let mut head = user;
    for next in chain_envs {
        let Some(RObject::Environment { enclos, .. }) = heap.object_mut(head) else {
            return Err(BootstrapError::Setup(
                "invalid default package environment".into(),
            ));
        };
        *enclos = next;
        head = next;
    }
    Ok(())
}

fn option_binding_error(error: env::EnvError) -> EvalError {
    EvalError::Condition(format!("defining .Options: {}", error.message(".Options")))
}

/// Internal writes bypass binding locks but require two live environments.
/// Validate both before changing the store or publishing either binding.
pub(crate) fn dot_options_targets(heap: &Heap) -> Result<[ValueId; 2], EvalError> {
    let base = heap.packages.base_env_id.ok_or(EvalError::TypeError(
        "missing base environment for .Options",
    ))?;
    let namespace = heap
        .packages
        .base_namespace_id
        .ok_or(EvalError::TypeError("missing base namespace for .Options"))?;
    let targets = [base, namespace];
    for target in targets {
        if !matches!(heap.object(target), Some(RObject::Environment { .. })) {
            return Err(option_binding_error(env::EnvError::NotAnEnvironment));
        }
    }
    Ok(targets)
}

/// Rebind the live options store's object form in base and its namespace.
pub fn sync_dot_options(heap: &mut Heap, interner: &mut SymbolInterner) -> Result<(), EvalError> {
    let targets = dot_options_targets(heap)?;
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
        .map_err(|error| EvalError::Condition(format!("naming .Options: {error}")))?;
    let sym = interner.intern_symbol(".Options");
    for target in targets {
        env::define_unlocked_internal(heap, target, sym, named).map_err(option_binding_error)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bootstrap_reports_invalid_wrapper_source() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let namespace = env::new_environment(&mut heap, ValueId::EMPTY_ENV);
        let error = install_source(
            &mut heap,
            &mut interner,
            namespace,
            "stats",
            "wrappers",
            "broken <- function(",
        )
        .unwrap_err();
        assert!(matches!(
            &error,
            BootstrapError::Parse {
                package: "stats",
                source: "wrappers",
                message,
            } if !message.is_empty()
        ));
        assert!(error.to_string().contains("parsing stats wrappers"));
    }

    #[test]
    fn bootstrap_stops_at_the_first_failing_wrapper() {
        let mut session = crate::session::Session::try_new().unwrap();
        let depth = session.heap.eval.eval_roots.frame_depth();
        let error = install_source(
            &mut session.heap,
            &mut session.interner,
            session.global_env,
            "base",
            "wrappers",
            "installed <- TRUE; stop('injected failure'); skipped <- TRUE",
        )
        .unwrap_err();
        assert_eq!(
            error.to_string(),
            "evaluating base wrappers, expression 2: injected failure"
        );
        assert_eq!(session.heap.eval.eval_roots.frame_depth(), depth);
        let bound = |name| {
            env::lookup_in_frame(
                &session.heap,
                session.global_env,
                session.interner.find_symbol(name).unwrap(),
            )
            .is_some()
        };
        assert!(bound("installed"));
        assert!(!bound("skipped"));
    }

    #[test]
    fn bootstrap_skips_only_absent_optional_namespaces() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        install_package_wrappers(&mut heap, &mut interner).unwrap();

        // An empty frame has no assignment primitive. A present but broken
        // namespace must report its wrapper failure.
        let stats = env::new_environment(&mut heap, ValueId::EMPTY_ENV);
        heap.register_loaded_namespace("stats", stats);
        let error = install_package_wrappers(&mut heap, &mut interner).unwrap_err();
        assert!(matches!(
            error,
            BootstrapError::Evaluation {
                package: "stats",
                source: "wrappers",
                expression: 1,
                ..
            }
        ));
    }

    #[test]
    fn bootstrap_never_substitutes_a_namespace_for_a_missing_attachment() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let base = env::new_environment(&mut heap, ValueId::EMPTY_ENV);
        let user = env::new_environment(&mut heap, base);
        let stats = env::new_environment(&mut heap, base);
        heap.register_loaded_namespace("stats", stats);
        let error = attach_default_packages(&mut heap, &mut interner, base, user).unwrap_err();
        assert_eq!(
            error.to_string(),
            "missing attachment for default package stats"
        );
    }

    #[test]
    fn options_keeps_successful_prefix_in_both_bindings_after_validation_failure() {
        let mut session = crate::session::Session::try_new().expect("initialize session");
        let outcome = session.eval_full("options(width=125L, digits=0L, width=150L)");
        assert_eq!(
            outcome.error.as_deref(),
            Some("invalid 'digits' parameter, allowed 1...22")
        );
        let values = session
            .eval_script(
                "cat(getOption('width'), .Options$width, .BaseNamespaceEnv$.Options$width, getOption('digits'))",
            )
            .unwrap();
        assert_eq!(values, "125 125 125 7");
    }

    #[test]
    fn options_rejects_broken_targets_before_changing_the_store_or_either_binding() {
        let mut session = crate::session::Session::try_new().expect("initialize session");
        let [base, namespace] = dot_options_targets(&session.heap).unwrap();
        let sym = session.interner.intern_symbol(".Options");
        let original = env::lookup_in_frame(&session.heap, base, sym)
            .unwrap()
            .value;
        let options = session.heap.eval.options.clone();
        let invalid = "defining .Options: invalid assignment environment";
        for (base_id, namespace_id, expected) in [
            (
                None,
                Some(namespace),
                "missing base environment for .Options",
            ),
            (Some(base), None, "missing base namespace for .Options"),
            (Some(ValueId::NIL), Some(namespace), invalid),
            (Some(base), Some(ValueId::NIL), invalid),
        ] {
            session.heap.packages.base_env_id = base_id;
            session.heap.packages.base_namespace_id = namespace_id;
            let outcome = session.eval_full("options(width=130L)");
            assert_eq!(outcome.error.as_deref(), Some(expected));
            assert_eq!(session.heap.eval.options, options);
            // Direct callers also must not replace the first binding before
            // discovering that the second target is invalid.
            assert!(sync_dot_options(&mut session.heap, &mut session.interner).is_err());
            for target in [base, namespace] {
                let binding = env::lookup_in_frame(&session.heap, target, sym).unwrap();
                assert_eq!(binding.value, original);
            }
        }
        session.heap.packages.base_env_id = Some(base);
        session.heap.packages.base_namespace_id = Some(namespace);
        session
            .eval_script("options(width=130L); stopifnot(.Options$width == 130L, getOption('width') == 130L)")
            .unwrap();
    }

    #[test]
    fn bootstrap_propagates_dispatch_failure_to_the_caller() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        heap.eval.primitive_dispatcher = Some(|_, _, _, _, _| {
            Err(r_core::eval::EvalError::TypeError("injected dispatcher failure").into())
        });
        let error = try_bootstrap_env(&mut heap, &mut interner).unwrap_err();
        assert!(
            matches!(
                &error,
                BootstrapError::Evaluation {
                    package: "base",
                    source: "namespace",
                    message,
                    ..
                } if message == "injected dispatcher failure"
            ),
            "{error}"
        );
    }
}
