use r_core::env;
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;

use super::container::{PACKAGE_ASSETS, PackageAsset, decode_metadata_asset};
use crate::session::{BootstrapError, define_startup_binding};

/// The known-generic table from base/R/zzz.R. Registration uses it before
/// walking the imports chain, exactly as GNU's namespace loader does.
fn known_s3_generic_home(generic: &str) -> Option<&'static str> {
    const BASE: &[&str] = &[
        "Math",
        "Ops",
        "Summary",
        "Complex",
        "matrixOps",
        "as.character",
        "as.data.frame",
        "as.environment",
        "as.matrix",
        "as.vector",
        "cbind",
        "labels",
        "print",
        "rbind",
        "rep",
        "seq",
        "seq.int",
        "plot",
        "sequence",
        "solve",
        "summary",
        "t",
    ];
    const UTILS: &[&str] = &["edit", "str"];
    const GRAPHICS: &[&str] = &[
        "contour", "hist", "identify", "image", "lines", "pairs", "points", "text",
    ];
    const STATS: &[&str] = &[
        "add1",
        "AIC",
        "anova",
        "biplot",
        "coef",
        "confint",
        "deviance",
        "df.residual",
        "drop1",
        "extractAIC",
        "fitted",
        "formula",
        "logLik",
        "model.frame",
        "model.matrix",
        "predict",
        "profile",
        "qqnorm",
        "residuals",
        "se.contrast",
        "terms",
        "update",
        "vcov",
    ];
    if BASE.contains(&generic) {
        Some("base")
    } else if UTILS.contains(&generic) {
        Some("utils")
    } else if GRAPHICS.contains(&generic) {
        Some("graphics")
    } else if STATS.contains(&generic) {
        Some("stats")
    } else {
        None
    }
}

fn ensure_base_s3_table(heap: &mut Heap, interner: &mut SymbolInterner, base: ValueId) -> ValueId {
    let sym = interner.intern_symbol(".__S3MethodsTable__.");
    if let Some(binding) = env::lookup_in_frame(heap, base, sym)
        && matches!(
            heap.object(binding.value),
            Some(RObject::Environment { .. })
        )
    {
        return binding.value;
    }
    let table = env::new_environment(heap, base);
    let _ = env::define(heap, base, sym, table);
    table
}

fn character_matrix_rows(
    heap: &Heap,
    interner: &SymbolInterner,
    matrix: ValueId,
) -> Option<Vec<Vec<String>>> {
    let dims = r_core::attrib::get_attrib(heap, interner, matrix, "dim")?;
    let RObject::Integer(shape) = heap.object(dims)? else {
        return None;
    };
    let &[rows, cols] = shape.as_slice() else {
        return None;
    };
    let rows = usize::try_from(rows).ok()?;
    let cols = usize::try_from(cols).ok()?;
    // Empty registration matrices (methods, stats4) are valid. Each row
    // otherwise needs a generic, a class and a method, in column-major order.
    let RObject::String(values) = heap.object(matrix)? else {
        return None;
    };
    if cols < 3 || rows.checked_mul(cols)? != values.len() {
        return None;
    }
    Some(
        (0..rows)
            .map(|row| {
                (0..cols)
                    .map(|col| interner.string_text(values[col * rows + row]).to_owned())
                    .collect()
            })
            .collect(),
    )
}

fn namespace_s3_table(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    package_or_base: &str,
    base: ValueId,
) -> Option<ValueId> {
    if package_or_base == "base" {
        return Some(ensure_base_s3_table(heap, interner, base));
    }
    let runtime = heap.packages.namespace_runtime.get(package_or_base)?;
    if let Some(table) = runtime.s3methods_env {
        return Some(table);
    }
    let ns = heap
        .packages
        .package_registry
        .get(package_or_base)
        .copied()?;
    let table = env::new_environment(heap, base);
    let sym = interner.intern_symbol(".__S3MethodsTable__.");
    let _ = env::define(heap, ns, sym, table);
    if let Some(runtime) = heap.packages.namespace_runtime.get_mut(package_or_base) {
        runtime.s3methods_env = Some(table);
    }
    Some(table)
}

/// Populate S3 method tables from the baked registration matrix. Method
/// bindings copy the registering namespace's lazy binding intact — the same
/// call-by-need object shape GNU's delayedAssign wrapper produces — while
/// generic-home placement follows the known-generic table and closure-home
/// rule closely enough for the baked base packages.
pub(super) fn populate_s3_methods(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    asset: &PackageAsset,
    base: ValueId,
) -> Result<(), BootstrapError> {
    let package = asset.name;
    let namespace = heap
        .packages
        .package_registry
        .get(package)
        .copied()
        .ok_or_else(|| asset.invalid("namespace"))?;
    let matrix = decode_metadata_asset(heap, interner, asset.s3methods, namespace)
        .ok_or_else(|| asset.invalid("S3methods.rds"))?;
    let rows = character_matrix_rows(heap, interner, matrix)
        .ok_or_else(|| asset.invalid("S3methods.rds"))?;
    let info = env::lookup_in_frame(heap, namespace, interner.intern_symbol(".__NAMESPACE__."))
        .ok_or_else(|| asset.invalid(".__NAMESPACE__."))?;
    define_startup_binding(heap, interner, info.value, package, "S3methods", matrix)?;
    for row in rows {
        let generic = row[0].clone();
        let class = row[1].clone();
        let mut method = row[2].clone();
        if method == "\0NA" || method.is_empty() {
            method = format!("{generic}.{class}");
        }
        // Registration is delayed when column four names a package. The
        // baked set does not need inter-package delayed registration yet;
        // those rows belong to a later namespace-loader wave.
        if row
            .get(3)
            .is_some_and(|pkg| pkg != "\0NA" && !pkg.is_empty())
        {
            continue;
        }
        let home = known_s3_generic_home(&generic)
            .map(str::to_string)
            .unwrap_or_else(|| {
                let generic_sym = interner.intern_symbol(&generic);
                if env::lookup_in_frame(heap, namespace, generic_sym).is_some() {
                    package.to_string()
                } else if let Some((owner, _)) = env::lookup(heap, namespace, generic_sym) {
                    // The owner environment already encodes the import provider;
                    // use it directly rather than forcing the generic during
                    // registration. Preserving call-by-need here is semantically
                    // important: bootstrap must not materialize arbitrary package
                    // bytecode graphs merely to build S3 tables.
                    heap.packages
                        .namespace_runtime
                        .iter()
                        .find_map(|(name, runtime)| {
                            (runtime.imports_env == Some(owner)).then(|| name.clone())
                        })
                        .unwrap_or_else(|| "base".to_string())
                } else {
                    "base".to_string()
                }
            });
        let Some(table) = namespace_s3_table(heap, interner, &home, base) else {
            continue;
        };
        let method_sym = interner.intern_symbol(&method);
        let Some((_, method_binding)) = env::lookup(heap, namespace, method_sym) else {
            continue;
        };
        let key = format!("{generic}.{class}");
        define_startup_binding(heap, interner, table, package, &key, method_binding.value)?;
    }
    Ok(())
}

/// Register the base namespace's R-level S3 methods exactly as
/// baseloader.R's `.S3_methods_table` walk arranges. Base has no lazy-load
/// database in the pure world, so the rows whose method closures come from
/// compatibility fragments install explicitly after those fragments load.
fn populate_base_rlevel_s3_methods(heap: &mut Heap, interner: &mut SymbolInterner, base: ValueId) {
    let home = heap.packages.base_namespace_id.unwrap_or(base);
    let table = ensure_base_s3_table(heap, interner, home);
    for method in [
        "anyDuplicated.array",
        "anyDuplicated.data.frame",
        "anyDuplicated.default",
        "anyDuplicated.matrix",
        "duplicated.array",
        "duplicated.data.frame",
        "duplicated.default",
        "duplicated.matrix",
        "unique.data.frame",
        "unique.default",
        "is.na.data.frame",
        "subset.data.frame",
        "subset.default",
        "subset.matrix",
        "with.default",
        "conditionCall.condition",
        "conditionMessage.condition",
        "as.character.condition",
        "as.character.default",
        "as.character.factor",
        "summary.default",
        "as.character.error",
        "as.POSIXlt.POSIXct",
        "print.condition",
        "pretty.default",
        "row.names<-.data.frame",
        "row.names<-.default",
        "split<-.data.frame",
        "split<-.default",
    ] {
        let sym = interner.intern_symbol(method);
        if let Some(binding) = env::lookup_in_frame(heap, home, sym) {
            let _ = env::define(heap, table, sym, binding.value);
        }
    }
    populate_base_s3_methods_matrix(heap, interner, base, home, table);
}

fn split_s3_method_name(name: &str) -> Option<(&str, &str)> {
    const MULTI_DOT_GENERICS: &[&str] = &[
        "all.equal",
        "as.Date",
        "as.POSIXct",
        "as.POSIXlt",
        "as.character",
        "as.complex",
        "as.data.frame",
        "as.difftime",
        "as.double",
        "as.environment",
        "as.expression",
        "as.factor",
        "as.function",
        "as.integer",
        "as.list",
        "as.logical",
        "as.matrix",
        "as.numeric",
        "as.ordered",
        "as.qr",
        "as.raw",
        "as.single",
        "as.table",
        "as.vector",
        "format.info",
        "is.finite",
        "is.infinite",
        "is.na",
        "is.na<-",
        "is.nan",
        "is.numeric",
        "row.names",
        "row.names<-",
        "seq.int",
        "sys.status",
    ];
    for generic in MULTI_DOT_GENERICS {
        if let Some(rest) = name.strip_prefix(generic)
            && let Some(cls) = rest.strip_prefix('.')
            && !cls.is_empty()
        {
            return Some((generic, cls));
        }
    }
    let idx = name.find('.')?;
    let (generic, rest) = name.split_at(idx);
    let cls = &rest[1..];
    if generic.is_empty() || cls.is_empty() {
        return None;
    }
    Some((generic, cls))
}

fn populate_base_s3_methods_matrix(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    base: ValueId,
    home: ValueId,
    table: ValueId,
) {
    let mut rows: Vec<(String, String)> = env::frame_symbols(heap, table)
        .into_iter()
        .filter_map(|sym| {
            let name = interner.symbol_name(sym);
            let (g, c) = split_s3_method_name(name)?;
            Some((g.to_owned(), c.to_owned()))
        })
        .collect();
    rows.sort();
    rows.dedup();
    let nrows = rows.len();
    let mut cells = Vec::with_capacity(nrows * 2);
    for (g, _) in &rows {
        cells.push(interner.intern_string(g));
    }
    for (_, c) in &rows {
        cells.push(interner.intern_string(c));
    }
    let roots = heap.eval.eval_roots.frame();
    let mat = roots.protect(heap.alloc(RObject::String(cells)));
    let dim_val = roots.protect(heap.alloc(RObject::Integer(vec![nrows as i32, 2])));
    let col_names = roots.protect(heap.alloc(RObject::String(vec![
        interner.intern_string("generic"),
        interner.intern_string("class"),
    ])));
    let dimnames_val = roots.protect(heap.alloc(RObject::List(vec![ValueId::NIL, col_names])));
    let dimnames_sym = interner.intern_symbol("dimnames");
    let dimnames_tag = roots.protect(heap.alloc(RObject::Symbol {
        name: dimnames_sym,
        value: ValueId::UNBOUND,
        internal: ValueId::NIL,
    }));
    let tail = roots.protect(heap.alloc(RObject::Pairlist {
        car: dimnames_val,
        cdr: ValueId::NIL,
        tag: dimnames_tag,
    }));
    let dim_sym = interner.intern_symbol("dim");
    let dim_tag = roots.protect(heap.alloc(RObject::Symbol {
        name: dim_sym,
        value: ValueId::UNBOUND,
        internal: ValueId::NIL,
    }));
    let chain = heap.alloc(RObject::Pairlist {
        car: dim_val,
        cdr: tail,
        tag: dim_tag,
    });
    if let Some(slot) = heap.get_mut(mat) {
        slot.attrib = chain;
    }
    let table_sym = interner.intern_symbol(".S3_methods_table");
    let _ = env::define(heap, base, table_sym, mat);
    if home != base {
        let _ = env::define(heap, home, table_sym, mat);
    }
}

/// Re-apply baked S3 registration after bootstrap's compatibility fragments
/// have overwritten their namespace bindings. Initial registration must copy
/// lazy bindings because package code is not yet overlaid; this second pass
/// preserves exactly the same table ownership while making rehomed fragment
/// methods the objects dispatch actually reaches.
pub fn refresh_s3_method_tables(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    base: ValueId,
) -> Result<(), BootstrapError> {
    for asset in PACKAGE_ASSETS {
        populate_s3_methods(heap, interner, asset, base)?;
    }
    populate_base_rlevel_s3_methods(heap, interner, base);
    Ok(())
}
